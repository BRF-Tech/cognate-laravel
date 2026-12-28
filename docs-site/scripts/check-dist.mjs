// Checks the built site: every internal link and anchor resolves, nothing loads from another host,
// and the pre-release settings are the same on every page.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { prerelease } from '../release.mjs'

const dist = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../.vitepress/dist')
const pages = fs
  .readdirSync(dist, { recursive: true })
  .map((f) => String(f).replaceAll('\\', '/'))
  .filter((f) => f.endsWith('.html'))
const html = Object.fromEntries(pages.map((p) => [p, fs.readFileSync(path.join(dist, p), 'utf8')]))
const decode = (s) => s.replaceAll('&quot;', '"').replaceAll('&#39;', "'").replaceAll('&amp;', '&')
const ids = Object.fromEntries(
  pages.map((p) => [p, new Set([...html[p].matchAll(/\s(?:id|name)="([^"]*)"/g)].map((m) => decode(m[1])))]),
)
const errors = []
let links = 0

for (const page of pages) {
  for (const [, raw] of html[page].matchAll(/<a\s[^>]*?href="([^"]*)"/g)) {
    const url = new URL(decode(raw), `https://site.invalid/${page.replace(/(index)?\.html$/, '')}`)
    if (url.host !== 'site.invalid') continue
    links += 1
    const file = decodeURI(url.pathname).slice(1)
    const target = [file, `${file}.html`, `${file}index.html`].find((f) => f && fs.statSync(path.join(dist, f), { throwIfNoEntry: false })?.isFile())
    if (!target) errors.push(`${page}: no page for ${raw}`)
    else if (url.hash && !ids[target]?.has(decodeURIComponent(url.hash.slice(1)))) errors.push(`${page}: no anchor for ${raw}`)
  }
  for (const [tag, url] of html[page].matchAll(/<(?:script|img|iframe|link)\s[^>]*?(?:src|href)="((?:https?:)?\/\/[^"]*)"[^>]*>/g)) {
    if (!tag.includes('rel="canonical"')) errors.push(`${page}: loads ${url}`)
  }
  if (/<meta name="robots" content="noindex">/.test(html[page]) !== prerelease) errors.push(`${page}: wrong robots tag`)
  if (page !== '404.html' && html[page].includes('class="prerelease"') !== prerelease) errors.push(`${page}: wrong pre-release label`)
}
// The main README sends its readers to these pages.
const readme = fs.readFileSync(new URL('../../README.md', import.meta.url), 'utf8')
for (const [url, file, , hash] of readme.matchAll(/https:\/\/cognate\.brf\.sh\/?([^\s)#]*)(#([^\s)]+))?/g)) {
  const target = [`${file}.html`, `${file}index.html`].find((f) => html[f])
  if (!target) errors.push(`README.md: no page for ${url}`)
  else if (hash && !ids[target].has(hash)) errors.push(`README.md: no anchor for ${url}`)
}
if (!pages.includes('404.html')) errors.push('404.html is missing')

console.log(`${pages.length} pages, ${links} internal links, ${errors.length} problems`)
if (errors.length) {
  console.error(errors.slice(0, 50).join('\n'))
  process.exit(1)
}
