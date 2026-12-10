---
title: Private browsing guide
description: How to browse with ECHeeweb, and how it protects your privacy and security.
sidebar:
  order: 1
---

:::caution
ECHeeweb is an early MVP. It shows many pages correctly, for example the front page of Slashdot. It does not yet support all web features. Read the [limits](#limits) before you use it every day.
:::

ECHeeweb makes privacy and security decisions for you. Each protection is on by default. You can see each setting on the `echeeweb://settings` page.

## Start the browser

Build and start the browser from the repository:

```bash
cargo run -p echeeweb --release
cargo run -p echeeweb --release -- https://slashdot.org/
```

The first command opens a window with the `echeeweb://newtab` page. This page makes no network request. The second command opens the window at an address.

## Use the browser

| Action | Mouse or keyboard |
|--------|-------------------|
| Go to an address | Click the address bar, type, and press Enter. Press Ctrl+L to select the address bar |
| Open a link | Click the link |
| Go back or forward | Click `<` or `>`, or press Alt+Left or Alt+Right |
| Reload | Click Reload, or press Ctrl+R or F5 |
| Open or close a tab | Click `+` or `x`, or press Ctrl+T or Ctrl+W |
| Scroll | Use the mouse wheel, the arrow keys, Page Up, Page Down, Home, End, or Space |
| Open the settings page | Click Settings |

The status bar shows the address of the link under the pointer.

## Privacy and security

- **Tracker blocking.** ECHeeweb does not send a request to known advertising and tracking domains. The toolbar shows how many requests it blocked.
- **No unrequested network traffic.** The browser makes a request only when you ask for a page or when a page needs a file. It does not send telemetry, crash reports or update checks.
- **Certificate checks.** ECHeeweb checks the certificate of each secure connection. It uses `rustls` with a Rust crypto provider. If the check fails, the page does not load, and the error page tells you why.
- **Pure Rust.** The network code, the page parser, the style engine, the layout code and the renderer are Rust. [Native code](/ECHeeweb/reference/native-code/) is limited to operating system bindings.

## Limits

This MVP does not yet support:

- Pages that need JavaScript to build their layout. Scripts run in a small JavaScript engine with a minimal `document` object. They do not change the page yet.
- Typing into page forms.
- Audio and video.
- Developer tools in the window.
- Saved cookies, history or passwords.
- Isolation of websites in separate processes.

## Test without a window

Use `--screenshot` to load a page and save a PNG file. No window opens.

```bash
cargo run -p echeeweb --release -- --screenshot https://slashdot.org/ slashdot.png 1280 1000
```

The last two numbers are the width and height. An optional fifth number scrolls the page down by that many pixels before it saves the image.
