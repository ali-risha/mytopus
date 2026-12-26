# Tests with the official MCP library

These tests let Mytopus talk to the official MCP library for Python. The library is the agent
(`client.py`), the server behind `mytopus run-tool` (`server.py`), or both. The tests themselves are
in `../official.rs`. They are skipped unless you name a Python that has the library.

The library speaks different versions of MCP, depending on its own version. So it is best to test
with both:

```
python -m venv old
python -m venv new
old/bin/python -m pip install mcp==1.30.0
new/bin/python -m pip install mcp==2.4.1
```

Then put both programs into the variable `MYTOPUS_TEST_PYTHON`, separated like the folders in
`PATH`, and run the tests:

```
MYTOPUS_TEST_PYTHON="$PWD/old/bin/python:$PWD/new/bin/python" cargo test -p mytopus --test official
```

On Windows the programs are called `old\Scripts\python.exe` and `new\Scripts\python.exe`, and the
sign between them is `;`.

The tests use folders of their own that are deleted afterwards. They never touch your agents, your
brain or your keychain.
