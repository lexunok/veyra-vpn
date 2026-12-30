"""TCP and UDP probes for tests/local-tunnel.sh, inside isolated namespaces."""
import socket
import socketserver
import sys
import threading

TARGET = ("198.51.100.2", 9000)
GATEWAY = "198.51.100.1"


class TcpEcho(socketserver.BaseRequestHandler):
    def handle(self):
        assert self.client_address[0] == GATEWAY
        sys.stdout.write(f"TCP {self.client_address[0]}\n")
        while data := self.request.recv(8192):
            self.request.sendall(data)


class UdpEcho(socketserver.BaseRequestHandler):
    def handle(self):
        assert self.client_address[0] == GATEWAY
        data, sock = self.request
        sock.sendto(data, self.client_address)


def serve():
    with socketserver.ThreadingTCPServer(TARGET, TcpEcho) as tcp:
        with socketserver.UDPServer(TARGET, UdpEcho) as udp:
            threading.Thread(target=udp.serve_forever, daemon=True).start()
            print("READY")
            tcp.serve_forever()


def probe(link):
    data = bytes([link]) + bytes(range(256)) * 256
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.settimeout(3)
        sock.connect(TARGET)
        for size in (1, 512, 1072):
            sock.send(data[:size])
            assert sock.recv(2048) == data[:size]
    with socket.create_connection(TARGET, timeout=5) as sock:
        sock.sendall(data)
        with sock.makefile("rb") as stream:
            assert stream.read(len(data)) == data


if __name__ == "__main__":
    if sys.argv[1] == "serve":
        serve()
    else:
        probe(int(sys.argv[1]))
