"""An agent that uses the official MCP library. See README.md.

The test writes its requests here as if this were the server, one JSON text per line. The library
brings each of them to the real server, and what it makes of the answer goes back to the test.

    python client.py <legacy|auto> <open folder> <program> [<argument> ...]
"""

import json
import os
import pathlib
import sys
from contextlib import asynccontextmanager

import anyio
from mcp import ClientSession, StdioServerParameters, stdio_client, types

try:
    from mcp import Client
except ImportError:  # Version 1 of the library only knows the versions with `initialize`.
    Client = None


@asynccontextmanager
async def connect(server, mode, roots):
    """The connection to a server, and the version of MCP on which both have agreed."""
    if Client is None:
        async with stdio_client(server) as (read, write):
            async with ClientSession(read, write, list_roots_callback=roots) as session:
                hello = await session.initialize()
                yield session, hello.protocolVersion
    else:
        async with Client(server, mode=mode, list_roots_callback=roots) as client:
            yield client, client.protocol_version


async def main(mode, folder, program, *arguments):
    async def roots(_context):
        return types.ListRootsResult(roots=[types.Root(uri=pathlib.Path(folder).as_uri())])

    # The library itself only hands on a few variables, and these keep the tests away from the
    # real folders of this computer.
    env = {name: value for name, value in os.environ.items() if name.startswith("MYTOPUS_")}
    server = StdioServerParameters(command=program, args=list(arguments), env=env)
    async with connect(server, mode, roots) as (session, version):
        while line := await anyio.to_thread.run_sync(sys.stdin.buffer.readline):
            request = json.loads(line)
            params = request.get("params", {})
            if request["method"] == "initialize":
                result = {"protocolVersion": version}
            elif request["method"] == "tools/list":
                result = dump(await session.list_tools())
            elif request["method"] == "tools/call":
                result = dump(await session.call_tool(params["name"], params["arguments"]))
            else:
                continue
            answer = {"jsonrpc": "2.0", "id": request["id"], "result": result}
            print(json.dumps(answer), flush=True)


def dump(result):
    return result.model_dump(mode="json", by_alias=True, exclude_none=True)


anyio.run(main, *sys.argv[1:])
