#!/usr/bin/env python3
"""Print QEMU's run state and CPU positions, to diagnose a stuck guest.

Usage: qmp-status.py <qmp-socket>
"""
import json
import socket
import sys


def main():
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(30)
        sock.connect(sys.argv[1])
        stream = sock.makefile("rw")

        def command(name, **arguments):
            message = {"execute": name}
            if arguments:
                message["arguments"] = arguments
            stream.write(json.dumps(message) + "\n")
            stream.flush()
            while True:
                reply = json.loads(stream.readline())
                if "return" in reply or "error" in reply:
                    return reply

        json.loads(stream.readline())
        command("qmp_capabilities")
        print("QEMU status:", command("query-status"))
        print(command("human-monitor-command", **{"command-line": "info cpus"}).get("return", ""))


if __name__ == "__main__":
    main()
