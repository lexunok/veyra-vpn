"""Exercise the actual Veyra daemon and helper in an isolated client network."""
import json
import os
import pathlib
import socket
import subprocess
import sys
import time

if sys.argv[1] == "dns":
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as dns:
        dns.bind(("198.51.100.2", 53))
        print("READY", flush=True)
        while True:
            data, peer = dns.recvfrom(1024)
            assert peer[0] == "198.51.100.1"
            dns.sendto(data[:2] + b"\x81\x80" + data[4:], peer)

def cmd(*args):
    return subprocess.check_output(args, text=True)

def request(message):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(4)
        s.connect("runtime/veyrad.sock")
        s.sendall(json.dumps(message).encode() + b"\n")
        response = json.loads(s.makefile("rb").readline())
        assert "Overview" in response, response
        for line in pathlib.Path("vpn.conf").read_text().splitlines():
            if line.startswith("PrivateKey"):
                assert line.split("=", 1)[1].strip() not in json.dumps(response)
        return response["Overview"]["session"]

def wait(phase):
    for _ in range(70):
        session = request("Overview")
        if session["phase"] == phase:
            return session
        if session["phase"] == "Failed":
            raise RuntimeError(session)
        time.sleep(0.15)
    raise RuntimeError(session)

def direct(expected):
    for address in ("192.0.2.1", "2001:db8:1::1"):
        ping = subprocess.run(["ping", "-c1", "-W1", "-I", "eth0", address],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        assert (ping.returncode == 0) == expected, address

daemon = subprocess.Popen([sys.argv[1]])
try:
    for _ in range(50):
        if os.path.exists("runtime/veyrad.sock"):
            break
        time.sleep(.05)
    direct(True)
    before = cmd("ip", "-4", "rule")
    request({"Import": str(pathlib.Path("vpn.conf").resolve())})
    stored = pathlib.Path("runtime/veyra/client.conf")
    assert stored.stat().st_mode & 0o777 == 0o600
    assert stored.read_bytes() == pathlib.Path("vpn.conf").read_bytes()
    request("Connect")
    assert wait("Connected")["locked"]
    assert "veyra0" in cmd("ip", "route", "get", "203.0.113.1")
    direct(False)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
        udp.settimeout(2)
        udp.connect(("203.0.113.53", 53))
        udp.send(bytes.fromhex("1234010000010000000000000000020001"))
        assert udp.recv(512)[:4] == bytes.fromhex("12348180")
    subprocess.run([sys.executable, "-I", "echo.py", "1"], check=True)
    time.sleep(1.2)
    stats = request("Overview")
    assert min(stats["rx"], stats["tx"]) > 65536, stats
    print("PASS daemon import, full IPv4, DNS redirect, IPv6 block and live counters")
    engines = [p.parent for p in pathlib.Path("/proc").glob("[0-9]*/cmdline")
               if p.exists() and b"amneziawg-go\0-f\0veyra0\0" in p.read_bytes()]
    assert len(engines) == 1, engines
    os.kill(int(engines[0].name), 9)
    assert wait("Retrying")["locked"]
    direct(False)
    assert wait("Connected")["retries"] >= 1
    subprocess.run([sys.executable, "-I", "echo.py", "1"], check=True)
    print("PASS Kill Switch during transport failure and automatic recovery")
    request("Disconnect")
    wait("Off")
    direct(True)
    assert before == cmd("ip", "-4", "rule")
    assert "veyra" not in cmd("nft", "list", "tables")
    print("PASS clean disconnect restores direct IPv4/IPv6 and policy routing")
    request("Connect")
    wait("Connected")
    daemon.terminate()
    daemon.wait(timeout=3)
    for _ in range(60):
        if "veyra0" not in cmd("ip", "link") and before == cmd("ip", "-4", "rule"):
            break
        time.sleep(.1)
    direct(False)
    daemon = subprocess.Popen([sys.argv[1]])
    for _ in range(50):
        try:
            assert request("Overview")["locked"]
            break
        except (ConnectionRefusedError,FileNotFoundError):
            time.sleep(.1)
    request("Reset")
    assert not wait("Off")["locked"]
    direct(True)
    print("PASS daemon loss keeps firewall until explicit reset")
finally:
    daemon.terminate()
    daemon.wait(timeout=3)
