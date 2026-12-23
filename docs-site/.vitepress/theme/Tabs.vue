<script setup>
const props = defineProps({
  tabs: { type: Array, required: true },
  label: { type: String, required: true },
  controls: { type: String, required: true },
})
const active = defineModel({ type: String, required: true })

// Arrow keys, Home and End move between the tabs.
function move(event) {
  const { tabs } = props
  const at = tabs.findIndex((tab) => tab.id === active.value)
  const to = {
    ArrowRight: (at + 1) % tabs.length,
    ArrowLeft: (at + tabs.length - 1) % tabs.length,
    Home: 0,
    End: tabs.length - 1,
  }[event.key]
  if (to === undefined) return
  event.preventDefault()
  active.value = tabs[to].id
  event.currentTarget.children[to].focus()
}
</script>

<template>
  <div class="tabs" role="tablist" :aria-label="label" @keydown="move">
    <button
      v-for="tab in tabs"
      :id="`tab-${tab.id}`"
      :key="tab.id"
      type="button"
      role="tab"
      :aria-selected="active === tab.id"
      :aria-controls="controls"
      :tabindex="active === tab.id ? 0 : -1"
      @click="active = tab.id"
    >
      {{ tab.label }}
    </button>
  </div>
</template>
