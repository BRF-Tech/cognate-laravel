// The pages of docs/, in the order the sidebar shows them.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

export const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..')
export const github = 'https://github.com/BRF-Tech/cognate-laravel'

export const sections = [
  { text: 'Start', pages: [['getting-started', 'Getting started'], ['coverage', 'What works']] },
  {
    text: 'Connect',
    pages: [
      ['bridge', 'Bridge'],
      ['bridge-peers', 'Three-way bridge'],
      ['connector', 'Connector'],
      ['php-request-guard', 'Checks before PHP'],
    ],
  },
  {
    text: 'Convert',
    pages: [
      ['php-facts', 'Facts'],
      ['audit', 'Auditor'],
      ['generate', 'Generator'],
      ['go', 'Go target'],
      ['diff', 'Differential testing'],
    ],
  },
  { text: 'Reference', pages: [['compat', 'Compatibility kit']] },
]

const listed = sections.flatMap((s) => s.pages.map(([name]) => name))
const written = fs
  .readdirSync(path.join(repo, 'docs'))
  .filter((f) => f.endsWith('.md'))
  .map((f) => f.slice(0, -3))
for (const name of written) {
  const stub = path.join(repo, 'docs-site/src/docs', `${name}.md`)
  if (!listed.includes(name) || !fs.existsSync(stub)) {
    throw new Error(`docs/${name}.md is not on the site: add it to .vitepress/pages.mjs and src/docs/`)
  }
}

// GitHub's heading anchors, so that a link works on both.
export const slugify = (text) =>
  text
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\p{M}\s_-]/gu, '')
    .replace(/\s/g, '-')

export const sidebar = sections.map(({ text, pages }) => ({
  text,
  items: pages.map(([name, title]) => ({ text: title, link: `/docs/${name}` })),
}))

// Links from docs/ to the rest of the repository open on GitHub, and `{{` in text is text, not Vue.
export function plainMarkdown(md) {
  for (const rule of ['text', 'code_inline']) {
    const render = md.renderer.rules[rule]
    md.renderer.rules[rule] = (...args) => render(...args).replaceAll('{{', '&#123;&#123;')
  }

  md.core.ruler.push('repository-links', (state) => {
    if (!state.env.relativePath?.startsWith('docs/')) return
    for (const token of state.tokens.flatMap((t) => t.children ?? [])) {
      const href = token.type === 'link_open' && token.attrGet('href')
      if (!href || !href.startsWith('../')) continue
      const [file, hash] = href.slice(3).split('#')
      const kind = fs.statSync(path.join(repo, decodeURI(file))).isDirectory() ? 'tree' : 'blob'
      token.attrSet('href', `${github}/${kind}/main/${file}${hash ? `#${hash}` : ''}`)
    }
  })
}
