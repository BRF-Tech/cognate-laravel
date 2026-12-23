// The home page's samples, cut out of the files the generator's tests compare byte for byte.
import fs from 'node:fs'
import path from 'node:path'
import { createMarkdownRenderer } from 'vitepress'
import { repo, github } from '../pages.mjs'

const files = {
  php: 'php/tests/fixtures/diff-app/app/Http/Controllers/NoteController.php',
  rust: 'crates/cognate-gen/tests/golden/diff-app/src/http/handlers/note_controller.rs',
  go: 'crates/cognate-go-gen/tests/golden/diff-app/handlers/note_controller.go',
}
const read = (file) => fs.readFileSync(path.join(repo, file), 'utf8').replace(/\r\n/g, '\n')

// From the line that starts a function to the line that closes it at the same indentation.
function cut(file, start) {
  const lines = read(file).split('\n')
  const from = lines.findIndex((l) => l.trimStart().startsWith(start))
  if (from < 0) throw new Error(`${file}: no line starts with "${start}"`)
  const indent = lines[from].match(/^\s*/)[0]
  const to = lines.findIndex((l, i) => i > from && l === `${indent}}`)
  return lines
    .slice(from, to + 1)
    .map((l) => l.slice(indent.length))
    .join('\n')
}

const samples = [
  { id: 'show', php: 'public function show(', rust: 'pub async fn show(', go: 'func NoteControllerShow(' },
  { id: 'update', php: 'public function update(', rust: 'pub async fn update(', go: 'func NoteControllerUpdate(' },
]

// The hero's three lines: [text, which of the shared words it is].
const cognates = [
  { lang: 'php', name: 'PHP', parts: [['$note', 1], ['->'], ['load', 2], ["('"], ['attachments', 3], ["')"]] },
  { lang: 'rust', name: 'Rust', parts: [['loaded', 1], ['.'], ['load', 2], ['(Note::'], ['attachments', 3], [').await?']] },
  { lang: 'go', name: 'Go', parts: [['php.'], ['Load', 2], ['(r, '], ['note', 1], [', "'], ['attachments', 3], ['")']] },
]
for (const { lang, parts } of cognates) {
  const text = parts.map(([t]) => t).join('')
  if (!read(files[lang]).includes(text)) throw new Error(`${files[lang]} no longer holds: ${text}`)
}

export default {
  watch: [...Object.values(files), 'README.md'].map((f) => path.join(repo, f)),
  async load() {
    const { markdown } = globalThis.VITEPRESS_CONFIG
    const md = await createMarkdownRenderer(repo, markdown, '/')
    const table = read('README.md').match(/^\| \| Laravel Rust .*(?:\n\|.*)+/m)
    if (!table) throw new Error('README.md: the coverage table is gone')
    return {
      cognates,
      coverage: md.render(table[0], {}),
      links: Object.fromEntries(Object.entries(files).map(([l, f]) => [l, `${github}/blob/main/${f}`])),
      samples: samples.map(({ id, ...starts }) => ({
        id,
        ...Object.fromEntries(
          Object.entries(starts).map(([lang, start]) => [
            lang,
            md.render(`\`\`\`${lang}\n${cut(files[lang], start)}\n\`\`\``, {}),
          ]),
        ),
      })),
    }
  },
}
