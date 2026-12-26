"""A server that uses the official MCP library. See README.md.

    python server.py program                   talks through its input and output
    python server.py web [json] [stateless]    says its address, and ends together with its input

On the web, it only lets those in who have the login from the variable API_KEY.
"""

import os
import socket
import sys
import threading
from typing import Annotated

import anyio
import uvicorn
from mcp.server.streamable_http import EventMessage, EventStore
from pydantic import Field

try:
    from mcp.server.mcpserver import Context, MCPServer

    FastMCP = None
except ImportError:  # Version 1 of the library.
    from mcp.server.fastmcp import Context, FastMCP


def add(a: int, b: int) -> int:
    """Adds two numbers."""
    return a + b


def greet(name: Annotated[str, Field(json_schema_extra={"x-mcp-header": "Name"})]) -> str:
    """Newer servers want to see the name in a header as well, and compare the two."""
    return f"Hello {name}!"


def login() -> str:
    """The login that this server was given."""
    return os.environ["API_KEY"]


async def count(to: int, context: Context) -> str:
    """Reports every step before the answer."""
    for step in range(to):
        await context.report_progress(step + 1, to)
    return "done"


async def folders(context: Context) -> str:
    """Asks the agent which folders it has open."""
    answer = await context.session.list_roots()
    return " ".join(str(root.uri) for root in answer.roots)


class Memory(EventStore):
    """Keeps everything that was sent, for those who call again."""

    def __init__(self):
        self.events = []
        self.calls = 0

    async def store_event(self, stream_id, message):
        self.events.append((stream_id, message))
        return str(len(self.events))

    async def replay_events_after(self, last_event_id, send_callback):
        self.calls += 1
        last = int(last_event_id)
        stream = self.events[last - 1][0]
        for number, (stream_id, message) in enumerate(self.events[last:], last + 1):
            if stream_id == stream and message is not None:
                await send_callback(EventMessage(message, str(number)))
        return stream


MEMORY = Memory()


async def later(context: Context) -> str:
    """Hangs up before it answers, if it can, and waits for the agent to call again."""
    calls = MEMORY.calls
    await context.close_sse_stream()
    for _ in range(40):
        await anyio.sleep(0.05)
        if MEMORY.calls > calls:
            return "You have called again."
    return "The line was never cut."


def make(options):
    """The server, and what `streamable_http_app` still needs to know."""
    if FastMCP is None:
        server, later_options = MCPServer("official"), options
    else:
        server, later_options = FastMCP("official", **options), {}
    for tool in (add, greet, login, count, folders, later):
        server.tool()(tool)
    return server, later_options


def locked(app):
    """Lets only those in who have the login."""
    expected = (b"authorization", f"Bearer {os.environ['API_KEY']}".encode())

    async def check(scope, receive, send):
        if scope["type"] == "http" and expected not in scope["headers"]:
            await send({"type": "http.response.start", "status": 401, "headers": []})
            await send({"type": "http.response.body"})
        else:
            held = []

            async def hold(message):
                # The library says that it has a message before it has really taken it. On a busy
                # computer, the next request can be faster then, and is refused.
                if held or message.get("status") == 202:
                    held.append(message)
                else:
                    await send(message)

            await app(scope, receive, hold)
            for message in held:
                await send(message)

    return check


def end_with_input():
    sys.stdin.buffer.read()
    os._exit(0)


def main(way, *options):
    if way == "program":
        make({})[0].run()
        return
    server, options = make(
        {
            "json_response": "json" in options,
            "stateless_http": "stateless" in options,
            "event_store": MEMORY,
            "retry_interval": 100,
        }
    )
    app = locked(server.streamable_http_app(**options))
    line = socket.socket()
    line.bind(("127.0.0.1", 0))
    # From now on, whoever is faster than the server only has to wait.
    line.listen()
    print(f"http://127.0.0.1:{line.getsockname()[1]}/mcp", flush=True)
    threading.Thread(target=end_with_input, daemon=True).start()
    uvicorn.Server(uvicorn.Config(app, log_level="error")).run(sockets=[line])


main(*sys.argv[1:])
