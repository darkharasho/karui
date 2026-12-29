# KarUI

Electron's programming model, drawn natively. *Karui* (軽い) means "light".

KarUI keeps what Electron apps are written in (a Node-style main process, the `electron` API, React and IPC) and replaces the web engine: React renders native [GPUI](https://www.gpui.rs/) elements instead of a web page. The goal is desktop apps that use a fraction of Electron's memory.

**Status:** early, and not released. [HML](https://github.com/darkharasho/hml), a mod manager, is the first app: it runs on KarUI on Linux and Windows, and a packaged HML can update itself from Electron to KarUI and back. That is tested end to end on both. The packaged app scrolls, types and uses memory as the last milestone's build did, and opens up to about 70 ms later. Next is a beta.

- [The design](docs/superpowers/specs/2026-12-20-karui-design.md)
- Results so far: [speed and memory against Electron](docs/results/m3.md), [packaging, updates and the way back](docs/results/m4.md)
- [Known gaps against Electron](docs/notes/known-gaps.md)
- [Packaging an app](packages/packager/README.md)

Made by darkharasho with Claude.
