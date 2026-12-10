<script lang="ts">
  // Add or edit a channel account. Which keys and settings are asked for comes entirely from
  // the channel registry in the backend, so a new channel needs no screen changes.
  import Toggle from "../lib/Toggle.svelte";
  import { onMount } from "svelte";
  import {
    clearCredential,
    getProfile,
    listChannels,
    listMarketplaces,
    saveProfile,
    setCredential,
    testConnection,
    type ChannelSpec,
    type CredentialKind,
    type Fulfilment,
    type Marketplace,
    type Profile,
    type TestOutcome,
  } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";
  import Menu from "../lib/Menu.svelte";

  let {
    id,
    onback,
    onguide,
  }: { id: string | null; onback: () => void; onguide: (channelId: string, profileId: string | null) => void } = $props();

  let channels = $state<ChannelSpec[]>([]);
  let marketplaces = $state<Marketplace[]>([]);
  let profileId = $state<string | null>(null);
  let profile = $state<Profile | null>(null);
  let channelId = $state<string | null>(null);

  let name = $state("");
  let marketplaceId = $state("");
  let fulfilment = $state<Fulfilment>("seller");
  let settings = $state<Record<string, string>>({});
  let syncOrders = $state(true);
  let syncPayments = $state(true);
  let syncInventory = $state(false);
  let paused = $state(false);
  let invoicePrefix = $state("");
  let creditPrefix = $state("");
  // New secret values typed by the user. Cleared once saved; never filled from the backend.
  let fresh = $state<Record<string, string>>({});
  let showOptional = $state(false);

  let busy = $state(false);
  let error = $state("");
  let notes = $state<string[]>([]);
  let outcome = $state<TestOutcome | null>(null);
  let leaving = $state(false);
  let form: HTMLFormElement | undefined = $state();

  const spec = $derived(channels.find((c) => c.id === channelId) ?? null);
  const storefronts = $derived(marketplaces.filter((m) => m.channel === channelId));
  const required = $derived(spec?.credentials.filter((c) => !c.optional) ?? []);
  const optional = $derived(spec?.credentials.filter((c) => c.optional) ?? []);
  // Optional settings (e.g. Ads profile id) open with the optional keys.
  const hint = (k: CredentialKind) => profile?.credentials.find((c) => c.kind === k)?.hint ?? null;

  const snapshot = () =>
    JSON.stringify([name.trim(), marketplaceId, fulfilment, settings, syncOrders, syncPayments, syncInventory, paused, invoicePrefix.trim(), creditPrefix.trim()]);
  let saved = $state("");
  const dirty = $derived(Object.values(fresh).some((v) => v.trim() !== "") || (spec !== null && snapshot() !== saved));

  function fill(p: Profile) {
    profile = p;
    profileId = p.id;
    channelId = p.marketplace.channel;
    name = p.name;
    marketplaceId = p.marketplace.id;
    fulfilment = p.fulfilment;
    settings = { ...p.settings };
    syncOrders = p.sync_orders;
    syncPayments = p.sync_payments;
    syncInventory = p.sync_inventory;
    paused = p.status === "paused";
    invoicePrefix = p.invoice_prefix ?? "";
    creditPrefix = p.credit_note_prefix ?? "";
    showOptional = showOptional || p.credentials.some((c) => c.optional && c.hint) || Object.keys(p.settings).length > 0;
    saved = snapshot();
  }

  function pick(cid: string) {
    channelId = cid;
    const s = channels.find((c) => c.id === cid)!;
    marketplaceId = marketplaces.find((m) => m.channel === cid)?.id ?? "";
    fulfilment = s.fulfilment[0].mode;
    if (!name) name = s.name;
    saved = "";
    queueMicrotask(() => form?.querySelector<HTMLInputElement>("input")?.select());
  }

  onMount(() => {
    profileId = id;
    Promise.all([listChannels(), listMarketplaces()])
      .then(([c, m]) => {
        channels = c;
        marketplaces = m;
        if (id) return getProfile(id).then(fill);
      })
      .catch((e) => (error = String(e)));
  });

  // The form's keys. While the channel picker shows, its Menu takes the keys instead.
  $effect(() => {
    if (!spec) return;
    queueMicrotask(() => form?.querySelector<HTMLInputElement>("input")?.focus());
    return pushKeys(onKey);
  });

  function onKey(e: KeyboardEvent): boolean {
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (ctrl && k === "s") return void save(), true;
    if (ctrl && k === "t") return void test(), true;
    if (ctrl && k === "g") return void openGuide(), true;
    if (e.key === "Escape") {
      if (dirty && !leaving) return (leaving = true), true;
      return onback(), true;
    }
    leaving = false;
    const t = e.target;
    if (e.key === "Enter" && (t instanceof HTMLInputElement || t instanceof HTMLSelectElement)) {
      // Enter moves to the next field, like Tab; on the last field it saves.
      const fields = Array.from(form?.querySelectorAll<HTMLElement>("input, select") ?? []);
      const i = fields.indexOf(t);
      if (i >= 0 && i < fields.length - 1) fields[i + 1].focus();
      else void save();
      return true;
    }
    return false;
  }

  async function save(): Promise<boolean> {
    if (busy || !spec) return false;
    busy = true;
    error = "";
    notes = [];
    leaving = false;
    try {
      const p = await saveProfile(profileId, {
        name,
        marketplace_id: marketplaceId,
        fulfilment,
        settings,
        sync_orders: syncOrders,
        sync_payments: syncPayments,
        sync_inventory: syncInventory,
        paused,
        invoice_prefix: invoicePrefix.trim() || null,
        credit_note_prefix: creditPrefix.trim() || null,
      });
      profileId = p.id;
      for (const [kind, value] of Object.entries(fresh)) {
        if (!value.trim()) continue;
        const r = await setCredential(p.id, kind, value);
        fresh[kind] = "";
        if (r.warning) notes.push(r.warning);
      }
      fresh = {};
      fill(await getProfile(p.id));
      notes = ["Saved.", ...notes];
      return true;
    } catch (e) {
      error = String(e);
      return false;
    } finally {
      busy = false;
    }
  }

  /** Save typed changes first, so coming back from the guide loses nothing. */
  async function openGuide() {
    if (!spec) return;
    if (dirty && !(await save())) return;
    onguide(spec.id, profileId);
  }

  async function test() {
    if (dirty && !(await save())) return;
    if (!profileId) return void (error = "Save the account first.");
    busy = true;
    outcome = null;
    try {
      outcome = await testConnection(profileId);
      fill(await getProfile(profileId));
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function remove(kind: CredentialKind) {
    if (!profileId) return;
    try {
      await clearCredential(profileId, kind);
      fill(await getProfile(profileId));
    } catch (e) {
      error = String(e);
    }
  }
</script>

{#if !spec}
  <h2>Add a channel account</h2>
  <p class="muted">Which channel is this account on? You'll use your own keys for it; nothing is shared with ecombites.</p>
  {#if channels.length}
    <Menu
      items={channels.map((c) => ({ id: c.id, title: c.name, note: c.api === "api" ? "connect with your own API keys" : "import report files" }))}
      label="Channel"
      onchoose={(m) => pick(m.id)}
      onescape={onback}
    />
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Choose · <kbd>/</kbd> Filter · <kbd>Esc</kbd> Back</p>
{:else}
  <h2>{profileId ? `Edit ${spec.name} account` : `Add a ${spec.name} account`}</h2>

  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    <label>
      Account name (your own label, e.g. “Main store”)
      <input bind:value={name} disabled={busy} />
    </label>
    {#if storefronts.length > 1}
      <label>
        Marketplace
        <select bind:value={marketplaceId} disabled={busy}>
          {#each storefronts as m (m.id)}<option value={m.id}>{m.name}</option>{/each}
        </select>
      </label>
    {/if}
    {#if spec.fulfilment.length > 1}
      <label>
        Who ships the orders?
        <select bind:value={fulfilment} disabled={busy}>
          {#each spec.fulfilment as f (f.mode)}<option value={f.mode}>{f.label}</option>{/each}
        </select>
      </label>
      <p class="muted small">If you use both on {spec.name}, add two accounts with the same keys: one for each.</p>
    {/if}

    {#each spec.settings.filter((f) => !f.optional) as f (f.key)}
      <label>
        {f.label} {#if f.help}<span class="small">({f.help})</span>{/if}
        <input bind:value={settings[f.key]} placeholder={f.placeholder} disabled={busy} spellcheck="false" />
      </label>
    {/each}

    {#if spec.api === "api"}
      <h3>Your {spec.name} API keys</h3>
      <p class="muted">
        Not set up yet? <button type="button" class="link" onclick={openGuide}><kbd>Ctrl+G</kbd> Step-by-step guide</button>.
        
      </p>
      {#each required as c (c.kind)}
        {@render secretField(c.kind, c.label, c.help)}
      {/each}

      {#if optional.length}
        <h3>
          Optional keys
          {#if !showOptional}<button type="button" class="link" onclick={() => (showOptional = true)}>Add</button>{/if}
        </h3>
        {#if showOptional}
          {#each optional as c (c.kind)}{@render secretField(c.kind, c.label, c.help)}{/each}
          {#each spec.settings.filter((f) => f.optional) as f (f.key)}
            <label>
              {f.label}
              <input bind:value={settings[f.key]} placeholder={f.placeholder} disabled={busy} spellcheck="false" />
            </label>
          {/each}
        {/if}
      {/if}

      <h3>What to bring in automatically</h3>
      <Toggle bind:checked={syncOrders} disabled={busy} label="Orders" />
      <Toggle bind:checked={syncPayments} disabled={busy} label="Payments and fees" />
      <Toggle bind:checked={syncInventory} disabled={busy} label="Stock levels" hint="Send your available stock to this channel" />
    {:else}
      <p class="muted">
        {spec.name} has no API you can connect, so there are no keys. You'll import the reports you download:
        {spec.files.join(" · ")}.
        <button type="button" class="link" onclick={openGuide}><kbd>Ctrl+G</kbd> How</button>
      </p>
    {/if}

    <h3>Invoices (optional, for Tally)</h3>
    <label>Invoice number prefix <input bind:value={invoicePrefix} placeholder="e.g. AMZ/26-27/" disabled={busy} /></label>
    <label>Credit note number prefix <input bind:value={creditPrefix} placeholder="e.g. AMZ-CN/26-27/" disabled={busy} /></label>
    <Toggle bind:checked={paused} disabled={busy} label="Pause this account" hint="Keeps its data, stops syncing" />
  </form>

  {#if busy}<p class="muted" aria-live="polite">Working…</p>{/if}
  {#each notes as n}<p class={n === "Saved." ? "muted" : "warn"}>{n}</p>{/each}
  {#if outcome}
    <section class="result" class:ok={outcome.ok} aria-live="polite">
      <strong>{outcome.headline}</strong>
      {#if outcome.details.length}<ul>{#each outcome.details as d}<li>{d}</li>{/each}</ul>{/if}
    </section>
  {/if}
  {#if leaving}<p class="warn">You have unsaved changes. <kbd>Esc</kbd> again to discard, <kbd>Ctrl+S</kbd> to save.</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint">
    <kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save ·
    {#if spec.api === "api"}<kbd>Ctrl+T</kbd> Save and test connection ·{/if}
    <kbd>Ctrl+G</kbd> Setup guide · <kbd>Esc</kbd> Back
  </p>
{/if}

{#snippet secretField(kind: CredentialKind, label: string, help: string)}
  <label>
    <span>{label} {#if hint(kind)}<span class="saved">saved {hint(kind)}</span>{:else}<span class="missing">not saved</span>{/if}</span>
    <input
      type="password"
      bind:value={fresh[kind]}
      placeholder={hint(kind) ? "Paste a new value to replace" : `Paste here (${help})`}
      disabled={busy}
      spellcheck="false"
    />
    {#if hint(kind)}<button type="button" class="link small" onclick={() => remove(kind)}>Remove saved {label}</button>{/if}
  </label>
{/snippet}

<style>
  h3 { margin: 1.4rem 0 0.4rem; font-size: 1.05rem; }
  select { font: inherit; max-width: 28rem; padding: 0.4rem; border: 1px solid var(--line); border-radius: 6px; background: var(--panel); color: var(--fg); }
  .saved { color: #15803d; font-size: 0.85rem; margin-left: 0.4rem; }
  .missing { color: var(--focus); font-size: 0.85rem; margin-left: 0.4rem; }
  .small { font-size: 0.85rem; }
  button.link { width: auto; display: inline; padding: 0 0.2rem; color: var(--accent); text-decoration: underline; background: none; }
  button.small { font-size: 0.85rem; justify-self: start; }
  .result { border: 1px solid var(--line); border-left: 4px solid var(--focus); border-radius: 6px; padding: 0.8rem 1rem; margin: 1rem 0; max-width: 46rem; background: var(--panel); }
  .result.ok { border-left-color: #15803d; }
  .result ul { margin: 0.5rem 0 0; padding-left: 1.2rem; }
</style>
