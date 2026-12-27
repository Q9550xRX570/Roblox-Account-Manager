@AGENTS.md

# Cloud sessions of Claude Code

- The container is thrown away. Only what is pushed stays, so push early and keep scripts that are useful later in
  `tools`.
- New sessions start from the default branch of the repository. Compare it with the newest `claude/` branch before you
  start, the work may be further there.
- Missing tools: `apt-get install -y gcc-mingw-w64-x86-64 wine wine64 xvfb xdotool imagemagick`,
  `rustup target add x86_64-pc-windows-gnu` and `pip install pillow`.
- Roblox and most other hosts are blocked. Warnings about cookies, updates or certificates in Wine come from that.
- Run the tests and the Windows check at the same time, the check with its own `CARGO_TARGET_DIR`.
