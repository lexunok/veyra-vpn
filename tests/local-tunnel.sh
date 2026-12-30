#!/usr/bin/env bash
# No sudo. The inner shell is PID 1 in an isolated user, PID and network namespace.
set -euo pipefail
cd "$(dirname "$0")/.."
transport=${1:-quic}
backend=
case $transport in
    quic) package=veyra-tunnel; example=local ;;
    awg)
        package=veyra-transport; example=awg
        scripts/build-awg.sh
        cargo build --locked -p veyra-daemon -p veyra-transport --bins
        backend=$(realpath "${CARGO_TARGET_DIR:-target}/awg")
        ;;
    *) echo "usage: $0 [quic|awg]" >&2; exit 2 ;;
esac
cargo build --locked -p "$package" --example "$example"
binary=$(realpath "${CARGO_TARGET_DIR:-target}/debug/examples/$example")
work=$(mktemp -d)
cleanup() {
    local status=$?
    if ((status)); then
        for log in "$work"/*.log; do
            if [[ -f $log ]]; then echo "=== ${log##*/}" >&2; tail -12 "$log" >&2; fi
        done
    fi
    # Only files created under our private, randomly named directory.
    find "$work" -depth -delete
}
trap cleanup EXIT
umask 077
cp tests/linux-client.sh tests/client.py tests/echo.py tests/awg-link.sh "$work/"
cd "$work"
snapshot() {
    ip -4 route show table main
    ip -6 route show table main
    cat /etc/resolv.conf
}
snapshot > before
host_net=$(readlink /proc/self/ns/net)
timeout -k 3 65 unshare --user --map-root-user --mount --net --pid --fork --kill-child --mount-proc \
    bash -eu -o pipefail -s -- "$binary" "$host_net" "$transport" "$backend" <<'LAB'
binary=$1
host_net=$2
transport=$3
backend=$4
[[ $$ == 1 && $(readlink /proc/self/ns/net) != "$2" ]] || exit 1
export LC_ALL=C
ip link set lo up
declare -a nodes clients servers
inside() { nsenter --target "${nodes[$1]}" --net -- "${@:2}"; }
new_node() {
    unshare --net sleep 80 &
    local pid=$!
    nodes[$1]=$pid
    for _ in {1..100}; do
        if [[ $(readlink "/proc/$pid/ns/net") != "$(readlink /proc/self/ns/net)" ]]; then
            inside "$1" ip link set lo up
            return
        fi
        sleep .02
    done
    return 1
}
wait_log() {
    for _ in {1..100}; do
        if grep -qs "^$2" "$1"; then return; fi
        sleep .05
    done
    echo "Missing $2 in $1" >&2
    return 1
}
# The target has no default route. A reply is possible only through server NAT.
new_node 0
ip link add uplink type veth peer eth0 netns "${nodes[0]}"
ip addr add 198.51.100.1/30 dev uplink
ip link set uplink up
inside 0 ip addr add 198.51.100.2/30 dev eth0
inside 0 ip link set eth0 up
echo 1 >/proc/sys/net/ipv4/ip_forward
iptables -P FORWARD DROP
iptables -A FORWARD -i uplink -o vt+ -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
iptables -t nat -A POSTROUTING -o uplink -s 10.77.0.0/16 -j MASQUERADE
target=198.51.100.2
inside 0 python3 -I -u echo.py serve >target.log 2>&1 &
wait_log target.log READY

issue() (
    mkdir "$1"
    cd "$1"
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 \
        -subj "/CN=Veyra Lab $1" -addext basicConstraints=critical,CA:TRUE \
        -keyout ca.key -out ca.pem 2>/dev/null
    for role in server client; do
        openssl req -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
            -subj "/CN=$role.test" -keyout "$role.key" -out req.csr 2>/dev/null
        printf 'basicConstraints=critical,CA:FALSE\nsubjectAltName=DNS:%s.test\nextendedKeyUsage=%sAuth\n' "$role" "$role" >ext
        openssl x509 -req -in req.csr -days 1 -CA ca.pem -CAkey ca.key -CAcreateserial \
            -extfile ext -out "$role.pem" 2>/dev/null
    done
)
for i in 1 2 3; do
    if [[ $transport == quic ]]; then issue "$i"; fi
    new_node "$i"
    ip link add "link$i" type veth peer eth0 netns "${nodes[$i]}"
    ip addr add "192.0.2.$((4*i-3))/30" dev "link$i"
    ip link set "link$i" up
    inside "$i" ip addr add "192.0.2.$((4*i-2))/30" dev eth0
    inside "$i" ip link set eth0 up
    if [[ $transport == quic ]]; then
        iptables -A FORWARD -i "vt$i" -o uplink -s "10.77.$i.2" -d "$target" -j ACCEPT
    fi
    if inside "$i" ip route get "$target" 2>/dev/null; then exit 1; fi
done
start_link() {
    local id=$1
    (cd "$id" && exec "$binary" server "$id") >"server$id.log" 2>&1 &
    servers[$id]=$!
    wait_log "server$id.log" LISTEN
    if [[ ${2:-} == reject ]]; then
        # The client trusts server 1 but presents the unrelated certificate of client 2.
        mkdir wrong
        cp 1/ca.pem 2/client.{pem,key} wrong/
        if (cd wrong && timeout 6 nsenter -t "${nodes[1]}" -n "$binary" client 1) >wrong.log 2>&1; then exit 1; fi
        wait_log server1.log REJECT
        if inside 1 ip link show vt1 2>/dev/null; then exit 1; fi
        echo 'PASS unrelated client rejected before TUN creation'
    fi
    (cd "$id" && exec nsenter -t "${nodes[$id]}" -n "$binary" client "$id") >"client$id.log" 2>&1 &
    clients[$id]=$!
    wait_log "server$id.log" UP
    wait_log "client$id.log" UP
    inside "$id" ip route add "$target/32" dev "vt$id" src "10.77.$id.2"
}
if [[ $transport == awg ]]; then
    source ./awg-link.sh
else
    start_link 1 reject
    start_link 2
    start_link 3
fi
probe() {
    inside "$1" ping -q -c 2 -i .1 -W 2 -M do -s 1072 "$target" >/dev/null
    inside "$1" python3 -I echo.py "$1"
}
for i in 1 2 3; do probe "$i" & probes[$i]=$!; done
for i in 1 2 3; do wait "${probes[$i]}"; done
[[ $(grep -c '^TCP 198[.]51[.]100[.]1$' target.log) == 3 ]]
echo 'PASS three simultaneous links: 1100-byte IPv4 ping, UDP and TCP echo via NAT'
tc qdisc add dev link1 root netem delay 15ms
probe 1
tc qdisc change dev link1 root netem loss 100%
if inside 1 ping -q -c1 -W1 "$target" >/dev/null; then exit 1; fi
probe 2
tc qdisc del dev link1 root
probe 1
echo 'PASS isolated packet loss, delay and recovery'
if [[ $transport == awg ]]; then
    check_awg
    exit 0
fi
kill "${clients[1]}" "${servers[1]}"
wait "${clients[1]}" || true
wait "${servers[1]}" || true
if inside 1 ip route get "$target" 2>/dev/null; then exit 1; fi
probe 3
start_link 1
probe 1
echo 'PASS no direct fallback; peer restart and reconnect'
LAB
snapshot > after
diff -u before after
echo 'PASS host routes and resolv.conf unchanged'
