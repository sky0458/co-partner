"""Temporary, loopback-only TLS/WSS reverse proxy for integration tests (no real deployment)."""

import selectors, socket, socketserver, ssl, threading


class _Forward(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            with socket.create_connection(
                ("127.0.0.1", self.server.backend), timeout=5
            ) as dest, selectors.DefaultSelector() as sel:
                sel.register(dest, selectors.EVENT_READ, self.request)
                sel.register(self.request, selectors.EVENT_READ, dest)
                while True:
                    for src, _ in sel.select(5):
                        data = src.fileobj.recv(65536)
                        if not data:
                            return
                        src.data.sendall(data)
        except (OSError, ssl.SSLError):
            return


class _Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = True


def start(backend, port, cert, key):
    proxy = _Server(("127.0.0.1", port), _Forward)
    proxy.backend = backend
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    proxy.socket = ctx.wrap_socket(proxy.socket, server_side=True)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    return proxy
