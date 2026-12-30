<script setup>
import { computed, ref } from 'vue'
import { useData } from 'vitepress'
import Tabs from './Tabs.vue'
import { data } from './samples.data.js'

const { theme } = useData()
const links = theme.value.nav.at(-1).items

const cases = [
  {
    id: 'index',
    label: 'Translated in full',
    note: 'Both targets translate index() in full. It stays a candidate until it answers like PHP in the comparison.',
  },
  {
    id: 'destroy',
    label: 'Not translated in full',
    note: 'destroy() deletes through a polymorphic relation, which isn’t translated yet. Both targets find the note, then stop before the first write. With PHP connected, PHP answers this route from the start.',
  },
]
const targets = [
  { id: 'rust', label: 'Laravel Rust' },
  { id: 'go', label: 'Laravel Go' },
]
const activeCase = ref('index')
const activeTarget = ref('rust')
const note = computed(() => cases.find((c) => c.id === activeCase.value).note)
const sample = computed(() => data.samples.find((s) => s.id === activeCase.value))
</script>

<template>
  <div class="home">
    <section class="hero">
      <div>
        <h1>Run one Laravel app across PHP, Rust and Go</h1>
        <p class="lead">
          Put Laravel Rust, Laravel Go or both in front of your Laravel PHP app. They get each request
          before PHP does, and visitors see one site with one login.
        </p>
        <p class="actions">
          <a class="button" href="/docs/getting-started">Get started</a>
          <a class="button quiet" href="https://github.com/BRF-Tech/cognate-laravel">View on GitHub</a>
        </p>
        <p class="status"><strong>Beta.</strong> <span v-html="data.status" /></p>
        <p class="links">
          <a v-for="link in links" :key="link.link" :href="link.link">{{ link.text }}</a>
        </p>
      </div>
      <figure class="flow">
        <figcaption>One site, in this order</figcaption>
        <ol>
          <li>
            <strong>A request comes in</strong>
            <span>Through your web server, nginx or Caddy.</span>
          </li>
          <li class="front">
            <strong>Rust, Go or both</strong>
            <span>Answer the routes they own. Check the rest: path, headers, body and files.</span>
          </li>
          <li>
            <strong>PHP</strong>
            <span>Your app as it is. It answers every other route, such as Filament and Livewire pages.</span>
          </li>
        </ol>
      </figure>
    </section>

    <section class="front">
      <h2>What stands in front is your choice</h2>
      <div class="vp-doc table" tabindex="0" role="region" aria-label="Who answers in each layout" v-html="data.front" />
      <div class="points">
        <div>
          <h3>Nothing to rewrite first</h3>
          <p>A route that isn’t translated goes to PHP by itself. Your packages keep working there.</p>
        </div>
        <div>
          <h3>One login</h3>
          <p>
            Where PHP answers some of the pages, the session, the CSRF token and flash messages are PHP’s in
            every layout.
          </p>
        </div>
        <div>
          <h3>Checked before PHP</h3>
          <p>
            Malformed requests, oversized forms and uploads to routes you didn’t list stop in front. This narrows
            the attack surface that reaches PHP. <a href="/docs/bridge#the-check-before-php">What it checks, and its limits</a>
          </p>
        </div>
      </div>
      <p><a href="/docs/getting-started#run-the-apps-together">Run the apps together</a></p>
    </section>

    <section id="install" class="install">
      <h2>Install</h2>
      <div class="vp-doc" v-html="data.install" />
    </section>

    <section class="ways">
      <h2>Two ways to use it</h2>
      <div>
        <h3>Connect</h3>
        <p>
          Keep the PHP app and write a new service in Rust or Go. The service calls PHP packages, knows
          who is logged in and follows the current tenant. Requests between them are signed and stay on a
          socket or a private network.
        </p>
        <p>Filament, Livewire and Horizon pages can go to PHP whole. Nothing has to be translated.</p>
        <p><a href="/docs/bridge">Read about the bridge</a></p>
      </div>
      <div>
        <h3>Convert</h3>
        <p class="note" v-html="data.convertNote" />
        <p>
          Generate the Laravel Rust or Laravel Go app that goes in front. It is written by rules, with no
          LLM involved. The generator reads its routes, types,
          models and database schema, and writes source code and a report. Routes it can’t translate in
          full stay in PHP, and
          <a href="/docs/getting-started#run-the-apps-together">the apps run together</a> as one site.
        </p>
        <p>
          Then replay the requests your own tests make on both apps, and compare the answers and the
          database changes.
        </p>
        <p><a href="/docs/generate">Read about the generator</a></p>
      </div>
    </section>

    <section class="sample">
      <h2>What the generator writes</h2>
      <figure class="cognates">
        <figcaption>
          <strong>cognate</strong>, <em>adjective</em>. Of words in different languages: descended from
          the same source.
        </figcaption>
        <dl>
          <div v-for="row in data.cognates" :key="row.lang">
            <dt>{{ row.name }}</dt>
            <dd><code><span v-for="([text, word], i) in row.parts" :key="i" :class="word && `word-${word}`">{{ text }}</span></code></dd>
          </div>
        </dl>
        <p>Part of one query in a sample app, and what the generator wrote for it.</p>
      </figure>
      <p class="intro">
        Real output for two small methods, taken from the files the project’s tests compare byte for byte.
      </p>
      <Tabs v-model="activeCase" :tabs="cases" label="Example method" controls="sample" />
      <div id="sample" role="tabpanel" :aria-labelledby="`tab-${activeCase}`">
        <p class="note">{{ note }}</p>
        <div class="columns">
          <div>
            <p class="source"><a :href="sample.links.php">{{ sample.name }}</a></p>
            <template v-for="s in data.samples" :key="s.id">
              <div v-show="s.id === activeCase" class="vp-doc" v-html="s.php" />
            </template>
          </div>
          <div>
            <Tabs v-model="activeTarget" :tabs="targets" label="Target" controls="output" />
            <div id="output" role="tabpanel" :aria-labelledby="`tab-${activeTarget}`">
              <template v-for="s in data.samples" :key="s.id">
                <div v-for="t in targets" v-show="s.id === activeCase && t.id === activeTarget" :key="t.id" class="vp-doc" v-html="s[t.id]" />
              </template>
              <p class="source"><a :href="sample.links[activeTarget]">See the whole file</a></p>
            </div>
          </div>
        </div>
      </div>
    </section>

    <section class="coverage">
      <h2>What is translated, and what stays in PHP</h2>
      <div class="intro">
        <p>
          What the generator can’t translate isn’t guessed. The route stays in the PHP app, and the report
          names the reason with its file and line. Where the table says 501, that is what the generated app
          answers without PHP. With PHP connected, <a href="/docs/coverage">two cases</a>
          can still answer <code>501 Not Implemented</code>.
        </p>
        <p>
          This is a goal the project tests against, not a guarantee. Known differences from PHP are still
          being closed. Go covers less than Rust today.
        </p>
      </div>
      <div class="vp-doc table" tabindex="0" role="region" aria-label="Coverage by target" v-html="data.coverage" />
      <p>
        <a href="/docs/coverage#limits-to-know-first">Limits to know first</a>. All limits: <a href="/docs/generate#limitations">Rust and shared</a>,
        <a href="/docs/go#what-the-laravel-go-target-doesnt-render-yet">Go</a>.
      </p>
    </section>
  </div>
</template>
