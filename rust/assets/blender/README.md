# MCP for Blender add-on

`blender_mcp.py` is `addon.py` from https://github.com/ahujasid/blender-mcp
(MIT, see `LICENSE`), taken unchanged at commit 7001b2845a5673984de660b98f1ea9ba3b95f0a5
(2026-11-04), add-on version 1.8, protocol 15.

The Ai-telier installs it into Blender and talks to it itself, on 127.0.0.1:9876:
the project's own Python MCP server (and `uv`) is not used. Blender is started
with `BLENDERMCP_NO_UPDATE_CHECK=1`; the add-on's telemetry and online asset
services are off by default and stay so.
