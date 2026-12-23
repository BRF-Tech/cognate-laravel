# docs-site

The website: a home page and the pages of [`docs/`](../docs), built with VitePress.

```sh
cd docs-site
npm ci
npm run dev       # local preview with reload
npm run build     # writes .vitepress/dist, then checks its links and pages
```

- **`docs/*.md` is the only copy of the text.** Each file in `src/docs/` only includes its page. The
  build stops when a page in `docs/` has no such file. Add the page to `sections` in
  `.vitepress/pages.mjs` too.
- **The home page's code samples** are read from the generator's fixture and golden files. Its
  coverage table and the note under "Convert" come from the main README, when the site is built.
- **Before the first beta**, `release.mjs` has `prerelease = true`: every page shows a "pre-release"
  label and asks search engines not to index it, and there is no sitemap. Set it to `false` for the
  release.
- The site is static and is served from the root of its domain, with clean URLs: `/docs/bridge` is
  `docs/bridge.html`.
