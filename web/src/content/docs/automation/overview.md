---
title: Browser automation
description: Use the display-free CLI and optional local automation.
sidebar:
  order: 1
---

:::caution
These commands are experimental. The protocol adapters implement a subset of their specifications.
:::

## Headless CLI

Open a local page and save the viewport as a PNG.

```sh
cargo run -p echeeweb -- --headless --window-size 1280,800 --screenshot page.png http://127.0.0.1:8000/
```

Use `--dump-dom` to write the page DOM to standard output.
Use `--javascript` to run the supported subset of classic scripts.
Use `--no-tracker-blocking` to turn off tracker blocking for this run.

The exit code is 0 for success, 1 for a command or output error, 2 for a fetch error, and 3 for a timeout.

## WebDriver BiDi

Start BiDi with `echeeweb --headless --bidi 0`. Port 0 lets the operating system select a free port.
Read the WebSocket address from standard error.
Keep the token in the address private. The listener accepts connections on IPv4 loopback.
Clients with an Origin header cannot connect.

The preview supports session start and end, context creation and close, tree queries, navigation, reload, viewport size, and PNG capture.
It also supports load subscriptions, primitive JavaScript results, and basic pointer and keyboard actions.
See the [WebDriver BiDi specification](https://www.w3.org/TR/webdriver-bidi/).

## MCP

Configure the client to start `echeeweb --headless --mcp-stdio`.
The client gets access through the process pipes. No socket opens.
The available tools are `navigate`, `snapshot`, `screenshot`, `click`, `type` and `back`.
Use `--mcp-allow-script` to enable page scripts and the `evaluate` tool.

The MCP server uses revision `2025-11-25`. See the [MCP stdio specification](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).

The CLI starts each server only when its flag is present.
Each automation session has its own cookies and page state.
