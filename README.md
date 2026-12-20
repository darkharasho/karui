# KarUI

Electron's programming model, drawn natively. *Karui* (軽い) means "light".

KarUI keeps what Electron apps are written in (a Node-style main process, the `electron` API, React and IPC) and replaces the web engine: React renders native [GPUI](https://www.gpui.rs/) elements instead of a web page. The goal is desktop apps that use a fraction of Electron's memory.

**Status:** early. Milestone 1 is a spike that runs HML's game grid on KarUI and measures it against Electron. See [the design](docs/superpowers/specs/2026-12-20-karui-design.md) and [the M1 plan](docs/superpowers/plans/2026-12-20-karui-m1-spike.md).

Made by darkharasho with Claude.
