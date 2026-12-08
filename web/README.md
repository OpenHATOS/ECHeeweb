# ECHeeweb documentation website

This folder contains the documentation website for users and developers of
ECHeeweb. The published site is <https://openhatos.github.io/ECHeeweb/>. It
is a static site made with [Astro Starlight](https://starlight.astro.build).

## Folders

| Path | Contents |
|------|----------|
| `src/content/docs/start/` | Introduction and first steps |
| `src/content/docs/browsing/` | Private browsing guide |
| `src/content/docs/devtools/` | Developer tools for website developers |
| `src/content/docs/automation/` | Automation, headless mode, Playwright, API and MCP |
| `src/content/docs/reference/` | Command-line flags, settings, protocol coverage and the native-code register |
| `public/` | Static files, for example the favicon |
| `astro.config.mjs` | Site configuration and sidebar |

The site is published with GitHub Pages under the base path `/ECHeeweb`. In
Markdown links to other pages of the site, start the path with `/ECHeeweb/`,
for example `[Automation](/ECHeeweb/automation/overview/)`. The workflow
`.github/workflows/docs.yml` builds the site for each pull request, and
deploys it for each push to `main` that changes `web/`.

The sidebar shows the pages of each folder automatically. To set the
sequence of the pages, use `sidebar.order` in the front matter of each page.

`reference/native-code.md` is generated from `native-exceptions.toml` by
`cargo xtask native-report`. Do not edit it by hand.

## Commands

Run these commands in this folder.

| Command | Result |
|---------|--------|
| `npm ci` | Installs the dependencies from `package-lock.json` |
| `npm run dev` | Starts a local server at `http://localhost:4321` |
| `npm run build` | Builds the site into `dist/` |
| `npm run preview` | Shows the built site from `dist/` |

## License

- The documentation content in `src/content/` is licensed under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). See
  [LICENSE-CC-BY-4.0](LICENSE-CC-BY-4.0).
- All other files in this folder (site code and configuration) are
  licensed under the MIT license. See [LICENSE-MIT](LICENSE-MIT).
