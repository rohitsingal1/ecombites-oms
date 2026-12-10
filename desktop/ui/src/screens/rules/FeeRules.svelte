<script lang="ts">
  // Pick a storefront, then manage its commission and weight/shipping fee rules.
  import { onMount } from "svelte";
  import { listChannels, listMarketplaces, listProfiles, type ChannelSpec, type Marketplace, type Profile } from "../../lib/ipc";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import RulesView from "./RulesView.svelte";

  let { onback }: { onback: () => void } = $props();

  let marketplaces = $state<Marketplace[]>([]);
  let channels = $state<ChannelSpec[]>([]);
  let accounts = $state<Profile[]>([]);
  let chosen = $state<Marketplace | null>(null);
  let error = $state("");

  onMount(() => {
    Promise.all([listMarketplaces(), listChannels(), listProfiles()])
      .then(([m, c, a]) => ((marketplaces = m), (channels = c), (accounts = a)))
      .catch((e) => (error = String(e)));
  });

  const inUse = (m: Marketplace) => accounts.some((a) => a.marketplace.id === m.id);
  const items = $derived<MenuItem[]>(
    [...marketplaces]
      .sort((a, b) => Number(inUse(b)) - Number(inUse(a)) || a.name.localeCompare(b.name))
      .map((m) => ({ id: m.id, title: m.name, note: inUse(m) ? "you sell here" : "" })),
  );
</script>

{#if chosen}
  <RulesView marketplace={chosen} spec={channels.find((c) => c.id === chosen!.channel) ?? null} onback={() => (chosen = null)} />
{:else}
  <h2>Fee rules</h2>
  <p class="muted">
    What each channel should charge you. When fees change, add a new rule with a start date.
  </p>
  <Menu {items} label="Storefronts" onchoose={(i) => (chosen = marketplaces.find((m) => m.id === i.id) ?? null)} onescape={onback} />
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Open · <kbd>/</kbd> Filter · <kbd>Esc</kbd> Back</p>
{/if}
