# Only in the lab's private mount, PID and network namespaces.
[[ $$ == 1 && $transport == awg && $(readlink /proc/self/ns/net) != "$host_net" ]] || exit 1
mount -t tmpfs -o mode=0755 tmpfs /usr/local/libexec
mkdir /usr/local/libexec/veyra
debug=$(dirname "$(dirname "$binary")")
cp "$backend/awg" "$backend/amneziawg-go" "$debug/veyra-net" /usr/local/libexec/veyra/
ip -6 addr add 2001:db8:1::1/64 dev link1 nodad
inside 1 ip -6 addr add 2001:db8:1::2/64 dev eth0 nodad
inside 1 ip route add default via 192.0.2.1
sed -e 's|AllowedIPs = .*|AllowedIPs = 0.0.0.0/0|' -e '/^\[Interface\]/a Address = 10.77.1.2/32\nDNS = 198.51.100.2' client1.conf > vpn.conf
inside 0 python3 -I client.py dns >dns.log 2>&1 &
wait_log dns.log READY
mkdir -m 700 runtime
inside 1 env XDG_RUNTIME_DIR="$PWD/runtime" XDG_CONFIG_HOME="$PWD/runtime" python3 -I client.py "$debug/veyrad"
