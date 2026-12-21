# Documentation website

[mdBook](https://rust-lang.github.io/mdBook/) builds the
[mzstd book](https://m-compressors.github.io/mzstd/), and GitHub Pages publishes
it. The book includes all pages in `docs/` and `architecture/`, with their charts,
CSV measurements, and environment records. Edit those files directly. There is
no second maintained copy of the documentation.

## Build locally

You need Python **3.10+** and the pinned book tools:

```sh
cargo install mdbook --version 0.5.4 --locked
cargo install mdbook-mermaid --version 0.17.1 --locked
python3 scripts/docs.py build
```

Open `target/book/index.html`, or serve the book with:

```sh
python3 scripts/docs.py serve
```

The server listens on `http://127.0.0.1:3000`. After you edit source Markdown,
stop the server and start it again. The server watches the generated source tree,
not the canonical directories. You do not need a Node.js installation or a runtime
CDN. Mermaid assets come from the pinned preprocessor, and the site serves them
with the book.

## How source files become pages

`scripts/docs.py` does these steps:

- It copies `docs/` and `architecture/` into ignored `target/book-src/`.
- It creates a table of contents.
- It extracts Mermaid's bundled JavaScript into `target/book-assets/`.
- It runs `mdbook build` with the root `book.toml`. The output goes to
  `target/book/`.

In the staged copy, README pages become `index.md` and the introductory page
becomes the root `index.md`. The script rewrites their links to match.

The sidebar has five parts in reading order: **Start here**, **Guides**,
**Performance and correctness**, **How it works**, and **Contributing**.
`GUIDE_PARTS` and `CONTRIBUTING` in `scripts/docs.py` hold the curated order.
Nested chapters, such as the per-level benchmark pages, stay folded until the
reader opens their parent.

Architecture entries follow the tables in `architecture/README.md`. Each
`##` section there that holds a specification table becomes a generated
landing page under `architecture/sections/`, with its specifications nested
beneath it. Every source Markdown file must appear in the table of contents, so a
missing architecture entry fails preparation. The script automatically adds a new
guide page at the end of **Guides** until the page receives a curated position.

Relative links between published pages stay local. Links to source files outside
the published directories point to GitHub's `main` branch. The script preserves
code fences. The staged index pages become `index.html` pages.

After rendering, the build checks local files **and heading anchors**, including
HTML links, images, and downloaded benchmark data. It also resolves every link
from the root `README.md` into the published site. Thus the build fails if you
rename a guide and do not update the README.

## Theme and diagrams

`book-theme/custom.css` sets the palette for the default light theme and the
`navy` dark theme, and styles tables, the sidebar, and the landing page
(`docs/introduction.md`). When a reader clicks a Mermaid diagram or activates it
from the keyboard, `book-theme/diagram-zoom.js` opens the diagram at its natural
size. `Close` or <kbd>Esc</kbd> returns it to the page. Both files are plain CSS
and JavaScript with no build step.

## Check the examples

```sh
python3 scripts/docs.py test-examples
```

`RECIPES` in `scripts/docs.py` lists the recipe guides. This command compiles and
runs each Rust program in those guides against the local crate with std and framed
features, plus Rayon. A fenced `rust` block in those guides must be a complete
program. Each program checks its decoded result. Temporary consumer source and
build products remain under `target/book-examples/`.

## Publish with GitHub Pages

In the repository settings, select **Pages → Build and deployment → Source →
GitHub Actions** once. `.github/workflows/pages.yml` then:

1. Builds and validates the book on pull requests and pushes to `main`.
2. Compiles and runs the documented recipes.
3. Uploads the static book as a Pages artifact.
4. Deploys only on `main` pushes or a manual run on `main`.

Pull requests validate the book, but do not publish it or receive Pages write
permissions. Deployment uses the `github-pages` environment and GitHub's Pages
actions. There is no generated-content branch. The site is under `/mzstd/`, and
relative asset links support that prefix and local previews.

See [documentation architecture](../architecture/documentation.md) for the
source/build boundaries and the [CI specification](../architecture/ci.md).
