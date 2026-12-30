# Sourced by local-tunnel.sh inside the isolated server namespace only.
[[ $$ == 1 && $transport == awg && $(readlink /proc/self/ns/net) != "$2" ]] || exit 1
# One private UAPI directory shared by four uniquely named interfaces.
mount -t tmpfs -o mode=0700 tmpfs /var/run
awg="$backend/awg"
# A failed configuration must leave the same interface name immediately reusable.
printf '[Interface]\nPrivateKey = invalid-test-marker\n' > invalid.conf
if "$binary" "$backend" vt0 invalid.conf >invalid.log 2>&1; then exit 1; fi
grep -q 'awg rejected profile' invalid.log
if grep -q 'invalid-test-marker' invalid.log || ip link show vt0 2>/dev/null; then exit 1; fi
[[ ! -e /var/run/amneziawg/vt0.sock ]]
echo 'PASS malformed profile rejected without leaking its contents or leaving an interface'
for key in 0 1 2 3 unknown; do
    "$awg" genkey > "$key.key"
    "$awg" pubkey < "$key.key" > "$key.pub"
done
{
    echo '[Interface]'
    printf 'PrivateKey = %s\n' "$(<0.key)"
    echo 'ListenPort = 51820'
    echo 'RandomTrailers = on'
    for i in 1 2 3; do
        echo '[Peer]'
        printf 'PublicKey = %s\n' "$(<"$i.pub")"
        echo "AllowedIPs = 10.77.$i.2/32"
    done
} > server.conf
"$binary" "$backend" vt0 server.conf >server.log 2>&1 &
server_pid=$!
wait_log server.log READY
[[ $("$awg" show vt0 random-trailers) == on ]]
ip addr add 10.77.0.1/32 dev vt0
ip link set vt0 mtu 1280 up
for i in 1 2 3; do
    ip route add "10.77.$i.2/32" dev vt0
    iptables -A FORWARD -i vt0 -o uplink -s "10.77.$i.2" -d "$target" -j ACCEPT
done

start_link() {
    local id=$1 key=${2:-$1}
    {
        echo '[Interface]'
        printf 'PrivateKey = %s\n' "$(<"$key.key")"
        echo 'RandomTrailers = on'
        echo '[Peer]'
        printf 'PublicKey = %s\n' "$(<0.pub)"
        echo "Endpoint = 192.0.2.$((4*id-3)):51820"
        echo "AllowedIPs = $target/32"
    } > "client$id.conf"
    nsenter -t "${nodes[$id]}" -n "$binary" "$backend" "vt$id" "client$id.conf" >"client$id.log" 2>&1 &
    clients[$id]=$!
    wait_log "client$id.log" READY
    [[ $(inside "$id" "$awg" show "vt$id" random-trailers) == on ]]
    inside "$id" ip addr add "10.77.$id.2/32" dev "vt$id"
    inside "$id" ip link set "vt$id" mtu 1280 up
    inside "$id" ip route add "$target/32" dev "vt$id" src "10.77.$id.2"
}
stop_client() {
    kill "${clients[$1]}"
    wait "${clients[$1]}"
    if inside "$1" ip route get "$target" 2>/dev/null; then exit 1; fi
}
assert_blocked() {
    inside "$1" ip route get "$target" | grep -q "dev vt$1"
    if inside "$1" ping -q -c1 -W1 "$target" >/dev/null; then
        echo 'Unexpected traffic from unauthorized peer' >&2
        exit 1
    fi
}

start_link 1 unknown
assert_blocked 1
"$awg" show vt0 latest-handshakes | awk '$2!=0{exit 1} END{if(NR!=3)exit 1}'
stop_client 1
echo 'PASS unregistered key: no handshake, no forwarded traffic'
for i in 1 2 3; do start_link "$i"; done

check_awg() {
    wait_log server.log 'PEERS 3 3'
    "$awg" show vt0 latest-handshakes | awk '$2==0{exit 1} END{if(NR!=3)exit 1}'
    echo 'PASS one AWG server, three authenticated peers'
    "$awg" set vt0 peer "$(<1.pub)" remove
    assert_blocked 1
    probe 2
    probe 3
    wait_log server.log 'PEERS 2 2'
    echo 'PASS revocation isolated to first peer'
    stop_client 1
    "$awg" set vt0 peer "$(<1.pub)" allowed-ips 10.77.1.2/32
    start_link 1
    probe 1
    "$awg" show vt0 latest-handshakes | awk '$2==0{exit 1} END{if(NR!=3)exit 1}'
    for i in 1 2 3; do stop_client "$i"; done
    source ./linux-client.sh
    kill "$server_pid"
    wait "$server_pid"
    if ip link show vt0 2>/dev/null; then exit 1; fi
    echo 'PASS restored peer and stopped all AWG interfaces'
}
