// What the site takes from the main README, so that the two never say different things: the version,
// the links, the status, the layouts, the install commands and the note that opens "2. Convert".
import fs from 'node:fs'
import path from 'node:path'
import { repo } from './pages.mjs'

export const site = 'https://cognate.brf.sh'

export function readme() {
  // The README names this site's pages in full, for GitHub, crates.io and Packagist.
  const text = fs
    .readFileSync(path.join(repo, 'README.md'), 'utf8')
    .replace(/\r\n/g, '\n')
    .replaceAll(`${site}/`, '/')
  const find = (what, pattern) => {
    const found = text.match(pattern)
    if (!found) throw new Error(`README.md: ${what} is gone`)
    return found[1]
  }
  const links = [...find('the line of links', /^(\[Website\].+)$/m).matchAll(/\[([^\]]+)\]\(([^)]+)\)/g)]
    .map(([, text, link]) => ({ text, link }))
    .filter(({ link }) => link.startsWith('https://') && link !== site)
  return {
    links,
    version: find('the install command', /cargo install --locked cargo-cognate --version (\S+)/),
    status: find('the status', /^> \*\*Status: (?:.+?)\*\* (.+)$/m),
    front: find('the table of what stands in front', /^(\| In front \|.*(?:\n\|.*)+)/m),
    install: find('"Install"', /^## Install\n\n([\s\S]+?)\n\n(?=## )/m),
    // Its links are README anchors: keep their text only.
    note: find('the note that opens "2. Convert"', /^## 2\. Convert\n\n> (.+)$/m).replace(/\[([^\]]+)\]\(#[^)]*\)/g, '$1'),
  }
}
