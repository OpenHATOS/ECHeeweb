---
title: Private browsing guide
description: Start the workstation browser and view its privacy controls.
sidebar:
  order: 1
---

:::caution
This is an experimental browser. Web content runs in the browser process.
Use this preview with pages that you trust.
:::

Start the x86-64 workstation build with an address.

```sh
cargo run -p echeeweb -- http://127.0.0.1:8000/
```

Start without an address to open the local new-tab page. Use the address bar to open an HTTP or HTTPS page.
The window has tabs, Back, Forward, Reload, and scroll controls.

Open **Settings** to see the privacy controls. The browser blocks known trackers by default.
The browser validates TLS certificates on each connection. Cookies stay in memory.
Page resources such as images use no cookies. The browser sends no telemetry.

To enable experimental JavaScript for the session, start with `--javascript`.
The preview runs classic scripts with a small DOM API.

The browser follows immediate HTML refresh redirects to HTTP and HTTPS pages.

The experimental DOM API includes element bounds, one-shot timers, and a performance clock.

When JavaScript is on, the HTML parser treats markup in `noscript` as text.
Page scripts can read the page URL and request HTTP or HTTPS navigation.
