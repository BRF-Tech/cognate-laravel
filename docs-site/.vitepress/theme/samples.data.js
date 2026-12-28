// The home page's samples, cut out of the files the generator's tests compare byte for byte.
import fs from 'node:fs'
import path from 'node:path'
import { createMarkdownRenderer } from 'vitepress'
import { repo, github } from '../pages.mjs'

const posts = {
  php: 'crates/cognate-gen/tests/fixtures/translate-app/app/app/Http/Controllers/PostController.php',
  rust: 'crates/cognate-gen/tests/golden/translate-app/src/http/handlers/post_controller.rs',
  go: 'crates/cognate-go-gen/tests/golden/translate-app/handlers/post_controller.go',
}
const notes = {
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

// The generator writes long lines. Let them wrap before a call, never inside an arrow.
const wrappable = (html) =>
  html.replace(/>([^<]+)</g, (_, text) => {
    const wrapped = text.replace(/-(?:&gt;|>)|\.(?=\w)|\.$/g, (m) =>
      m[0] === '-' ? `<wbr><span class="arrow">${m}</span>` : `<wbr>${m}`,
    )
    return `>${wrapped}<`
  })

const samples = [
  { id: 'index', files: posts, php: 'public function index(', rust: 'pub async fn index(', go: 'func PostControllerIndex(' },
  { id: 'destroy', files: notes, php: 'public function destroy(', rust: 'pub async fn destroy(', go: 'func NoteControllerDestroy(' },
]

// The hero's three lines: [text, which of the shared words it is].
const cognates = [
  { lang: 'php', name: 'PHP', parts: [['->'], ['orderByDesc', 1], ["('"], ['id', 2], ["')->"], ['limit', 3], ['(10)']] },
  { lang: 'rust', name: 'Rust', parts: [['.'], ['order_by', 1], ['(Post::'], ['id', 2], ['.'], ['desc', 1], ['()).'], ['limit', 3], ['(10)']] },
  { lang: 'go', name: 'Go', parts: [['.'], ['OrderByDesc', 1], ['("'], ['id', 2], ['").'], ['Limit', 3], ['(10)']] },
]
for (const { lang, parts } of cognates) {
  const text = parts.map(([t]) => t).join('')
  if (!read(posts[lang]).includes(text)) throw new Error(`${posts[lang]} no longer holds: ${text}`)
}

export default {
  watch: [...Object.values(posts), ...Object.values(notes), 'README.md'].map((f) => path.join(repo, f)),
  async load() {
    const { markdown } = globalThis.VITEPRESS_CONFIG
    const md = await createMarkdownRenderer(repo, markdown, '/')
    // The README names its pages in full, for crates.io and Packagist. Here they are this site's own.
    const readme = read('README.md').replaceAll(`${github}/blob/main/docs/`, 'docs/')
    const table = readme.match(/^\| \| Laravel Rust .*(?:\n\|.*)+/m)
    if (!table) throw new Error('README.md: the coverage table is gone')
    // The note that opens "2. Convert". Its links are README anchors: keep their text only.
    const note = readme.match(/^## 2\. Convert\n\n> (.+)$/m)
    if (!note) throw new Error('README.md: the note that opens "2. Convert" is gone')
    return {
      cognates,
      convertNote: md.renderInline(note[1].replace(/\[([^\]]+)\]\(#[^)]*\)/g, '$1'), {}),
      coverage: md.render(table[0], {}),
      samples: samples.map(({ id, files, ...starts }) => ({
        id,
        name: path.basename(files.php),
        links: Object.fromEntries(Object.entries(files).map(([l, f]) => [l, `${github}/blob/main/${f}`])),
        ...Object.fromEntries(
          Object.entries(starts).map(([lang, start]) => [
            lang,
            wrappable(md.render(`\`\`\`${lang}\n${cut(files[lang], start)}\n\`\`\``, {})),
          ]),
        ),
      })),
    }
  },
}
