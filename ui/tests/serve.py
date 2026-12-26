"""Look at the screens in a browser, with invented data.

    python ui/tests/serve.py [new|empty|friendly|hostile|hostile-new] [port]
"""

import sys

from mock.data import SCENES
from mock.server import Server

if __name__ == "__main__":
    scene = sys.argv[1] if len(sys.argv) > 1 else "friendly"
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    if scene not in SCENES:
        raise SystemExit(f"Choose one of: {', '.join(SCENES)}")
    server = Server(SCENES[scene](), port)
    print(f"Open {server.address}\nThis address works once. Stop with Ctrl+C.", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
