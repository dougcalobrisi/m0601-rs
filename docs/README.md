# Documentation site

The `m0601` documentation site, built with [Hugo](https://gohugo.io/), the
[hugo-book](https://github.com/alex-shpak/hugo-book) theme and
[doug-sh-docs](https://github.com/dougcalobrisi/doug-sh-docs), the look shared by the
doug.sh docs sites. It is served at <https://doug.sh/docs/m0601-rs/>.

**`content/` is the canonical documentation.** The root `README.md` is the project's
landing page; `USAGE.md` and `PROTOCOL.md` are pointers into `content/`, kept so
existing in-repo links and rustdoc references don't dead-end. When the CLI or the
library API changes, update the page under `content/` — that is the copy readers are
sent to, and the only one that needs to be right.

A useful backstop: the Rust snippets in `content/docs/library/` mirror
`m0601/examples/usage_doc_check.rs`, which CI compiles. A documented signature that
drifts from the real API breaks the build. Prose is not covered by that, so CLI flag
and behavior changes still need a deliberate pass over `content/docs/cli/`.

## Prerequisites

- **Hugo** ≥ 0.158 (hugo-book v0.16.0's minimum). The standard build is enough;
  the extended one is no longer needed.
- **Go**, which Hugo uses to fetch its modules.

The theme and the shared look are Hugo modules, not files in this repository:
`hugo.toml` imports `github.com/dougcalobrisi/doug-sh-docs` and then
`github.com/alex-shpak/hugo-book`, and `go.mod` / `go.sum` pin their versions. Hugo
downloads them on the first build.

## Pages and links

- A page does not start with its own `# Title`: the theme prints the front-matter
  `title` as the page's H1 (and as its menu entry).
- Link to another page by its relative path, `[FAQ](faq.md#spins-then-stops)`,
  not with `relref`. The links then also open the right file on GitHub (custom
  `{#id}` anchors only work on the site), and a link to a page that does not exist
  fails the build (`BookPortableLinks = 'error'` in `hugo.toml`). Hugo does not check
  the `#anchor` part; `scripts/check-docs-links.py` does, on the built site.
- A page that moves keeps its old URL in `aliases:` in its front matter, and a page that
  is removed leaves its URL in the `aliases:` of the nearest page. `published-urls.txt`
  lists every page URL ever published; the check fails if one is missing or a new page is
  not listed. Delete a line only to retire a URL on purpose.
- When a heading's id changes, list the old id under `movedAnchors` in the page's front
  matter with its new place (`"#new-id"`, or a site path such as
  `"docs/faq/#spins-then-stops"`), and links to the old id go on to it. Each page lists
  the id of the `# Title` it used to start with, which now leads to the page itself.

## Moving to a new theme version

```sh
cd docs
hugo mod get github.com/dougcalobrisi/doug-sh-docs@vX.Y.Z
hugo mod get github.com/alex-shpak/hugo-book@vX.Y.Z
```

Commit `go.mod` and `go.sum`, build, and read both projects' release notes first:
doug-sh-docs overrides some of hugo-book's files, so a new hugo-book version may
need a matching doug-sh-docs release.

## Preview locally

```sh
cd docs
hugo server        # live-reload at http://localhost:1313/docs/m0601-rs/
```

## Build

```sh
cd docs
hugo --cleanDestinationDir --minify --printPathWarnings --panicOnWarning   # into docs/public/ (gitignored)
cd ..
python3 scripts/check-docs-links.py docs/public --hugo-config docs/hugo.toml --published-urls docs/published-urls.txt
```

The link check needs Python 3.10 or later and nothing else.

## CI and deployment

The site lives in its own workflow, `.github/workflows/docs-site.yml`, separate
from the Rust CI suite. It **deploys on every push to `main` that touches
`docs/**`, `scripts/check-docs-links.py` or the workflow file** (Rust-only commits skip it). A pull request that
touches the same paths builds the site without deploying it, so a broken link fails
the pull request. It can also be run by hand via `workflow_dispatch` with a `deploy`
checkbox (default on; a run from another branch than `main` never deploys):

- **unchecked** — build only. Sets up Go, installs pinned Hugo (checksum-verified),
  and runs `hugo --minify --printPathWarnings --panicOnWarning`, so a missing
  layout or a broken link fails the build instead of shipping quietly. Then runs
  `scripts/check-docs-links.py`.
- **checked** — the same build, then deploys `docs/public/` to GitHub Pages via
  `actions/deploy-pages`.

`baseURL` comes from `hugo.toml` and is not overridden at build time: GitHub Pages
hosts the site, and <https://doug.sh/docs/m0601-rs/> proxies it. The rustdoc API
reference (`cargo doc --no-deps -p m0601`) is still planned for `/api/` and is not
published by this workflow.
