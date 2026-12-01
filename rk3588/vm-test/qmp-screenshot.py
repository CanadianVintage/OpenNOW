#!/usr/bin/env python3
"""Save a PNG of QEMU's screen through its QMP control socket.

Usage: qmp-screenshot.py <qmp-socket> <output.png>
"""
import json
import socket
import sys


def main():
    sock_path, output = sys.argv[1], sys.argv[2]
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(60)
        sock.connect(sock_path)
        stream = sock.makefile("rw")

        def command(name, **arguments):
            message = {"execute": name}
            if arguments:
                message["arguments"] = arguments
            stream.write(json.dumps(message) + "\n")
            stream.flush()
            while True:
                reply = json.loads(stream.readline())
                if "return" in reply:
                    return reply["return"]
                if "error" in reply:
                    raise RuntimeError(reply["error"])

        json.loads(stream.readline())  # greeting
        command("qmp_capabilities")
        command("screendump", filename=output, format="png")
    print(f"Saved {output}")


if __name__ == "__main__":
    main()
