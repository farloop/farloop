#!/usr/bin/env python3
"""Forwards 127.0.0.1:8765 on this Mac to a port the container publishes.

scripts/fake-cli.py --consent serves its demo consent page on port 8765 of the machine it
runs on, and the sign-in URL it hands out says http://127.0.0.1:8765. The simulator's
browser asks the Mac for that, so while such a login runs, the Mac's port leads to the container.
"""
import socket, sys, threading


def pump(source, sink):
    try:
        while data := source.recv(65536):
            sink.sendall(data)
    except OSError:
        pass
    finally:
        try:
            sink.shutdown(socket.SHUT_WR)
        except OSError:
            pass


server = socket.socket()
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
try:
    server.bind(("127.0.0.1", 8765))
except OSError:
    sys.exit("forward: port 8765 is in use on this Mac (another fake-cli.py --consent?)")
server.listen()
while True:
    client, _ = server.accept()
    try:
        upstream = socket.create_connection(("127.0.0.1", int(sys.argv[1])))
    except OSError:
        client.close()
        continue
    threading.Thread(target=pump, args=(client, upstream), daemon=True).start()
    threading.Thread(target=pump, args=(upstream, client), daemon=True).start()
