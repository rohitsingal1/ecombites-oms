<script lang="ts">
  // What each channel listing should show, from available stock and each product's sharing rule.
  // Accounts with API sync (WooCommerce for now) are sent automatically with S; for the rest,
  // copy the numbers (Ctrl+K copies "SKU,quantity" lines) and mark them updated (U).
  import { onMount } from "svelte";
  import { listProfiles, markStockUpdated, pushPlan, syncAccount, SYNC_CHANNELS, setListingSync, type ListingSyncForm, type PushLine } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { when } from "../../lib/format";
  import DataTable, { type Column } from "../../lib/DataTable.svelte";

  let { onback }: { onback: () => void } = $props();

  let rows = $state<PushLine[]>([]);
  let onlyChanged = $state(true);
  let selected = $state<string[]>([]);
  let editing = $state<PushLine | null>(null);
  let f = $state<ListingSyncForm>({ max_qty: "", share_pct: "", manual_qty: "" });
  let note = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();
  let syncing = $state(false);

  // Sync every active account whose channel the app can reach by API.
  async function syncNow() {
    if (syncing) return;
    syncing = true;
    note = "Syncing…";
    error = "";
    try {
      const accounts = (await listProfiles()).filter(
        (p) => p.status !== "paused" && SYNC_CHANNELS.includes(p.marketplace.channel),
      );
      if (!accounts.length) {
        note = "";
        error = "No account can sync automatically yet. Only WooCommerce can for now.";
        return;
      }
      const parts: string[] = [];
      const problems: string[] = [];
      for (const a of accounts) {
        try {
          const r = await syncAccount(a.id);
          parts.push(`${a.name}: ${r.orders_saved} order(s), ${r.stock_sent} quantity(ies) sent`);
          problems.push(...r.problems.map((m) => `${a.name}: ${m}`));
        } catch (e) {
          problems.push(`${a.name}: ${e}`);
        }
      }
      note = parts.join(" · ");
      error = problems.join("\n");
      await refresh();
    } finally {
      syncing = false;
    }
  }

  async function refresh() {
    try {
      rows = await pushPlan();
      selected = selected.filter((id) => rows.some((r) => r.id === id));
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  const visible = $derived(onlyChanged ? rows.filter((r) => r.changed) : rows);
  const MODE: Record<string, string> = { full: "all available", split: "share", manual: "fixed", off: "off" };

  const cols: Column[] = [
    { key: "account", label: "Channel account" },
    { key: "sku", label: "Listing" },
    { key: "avail", label: "Available", align: "right" },
    { key: "qty", label: "Should show", align: "right" },
    { key: "last", label: "Last updated" },
  ];

  const targets = (cur: PushLine | undefined) => (selected.length ? [...selected] : cur ? [cur.id] : []);

  async function mark(ids: string[]) {
    if (!ids.length) return;
    try {
      const n = await markStockUpdated(ids);
      note = `${n} listing(s) marked as updated on the channel.`;
      selected = [];
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function copy(ids: string[]) {
    const pick = ids.length ? rows.filter((r) => ids.includes(r.id)) : visible;
    const byAccount = new Map<string, PushLine[]>();
    for (const r of pick) byAccount.set(r.profile_name, [...(byAccount.get(r.profile_name) ?? []), r]);
    const text = [...byAccount.entries()]
      .map(([acc, ls]) => `# ${acc}\nsku,quantity\n${ls.map((l) => `${l.channel_sku},${l.qty}`).join("\n")}`)
      .join("\n\n");
    try {
      await navigator.clipboard.writeText(text);
      note = `Copied ${pick.length} line(s) as “sku,quantity”. Paste them into the channel's stock update file or screen, then press U.`;
    } catch {
      error = "The clipboard isn't available here.";
    }
  }

  function edit(r: PushLine | undefined) {
    if (!r) return;
    editing = r;
    f = { max_qty: "", share_pct: "", manual_qty: "" };
    error = "";
    queueMicrotask(() => form?.querySelector<HTMLElement>("input")?.focus());
  }

  $effect(() => {
    if (!editing) return;
    return pushKeys(formKeys({ form: () => form, save: () => void saveEdit(), back: () => (editing = null) }));
  });

  async function saveEdit() {
    if (!editing) return;
    try {
      await setListingSync(editing.listing_id, f);
      note = "Saved.";
      editing = null;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function keys(e: KeyboardEvent, cur: PushLine | undefined): boolean {
    const ctrl = e.ctrlKey || e.metaKey;
    if (ctrl && e.key.toLowerCase() === "k") return void copy(selected), true;
    if (ctrl || e.altKey) return false;
    const k = e.key.toLowerCase();
    if (k === "h") return (onlyChanged = !onlyChanged), true;
    if (k === "u") return void mark(targets(cur)), true;
    if (k === "e") return edit(cur), true;
    if (k === "r") return void refresh(), true;
    if (k === "s") return void syncNow(), true;
    return false;
  }
</script>

<div class="page-head">
  <div>
    <h2>Channel stock</h2>
    <p>What each listing should show, so you never oversell. Synced channels update by themselves.</p>
  </div>
  <button class="btn primary" onclick={syncNow} disabled={syncing}>{syncing ? "Syncing…" : "Sync now"} <kbd>S</kbd></button>
</div>

{#if editing}
  <section class="card">
    <h3>Listing {editing.channel_sku} on {editing.profile_name}</h3>
    <p class="muted small">Product {editing.product_sku} shares stock the “{MODE[editing.mode]}” way (change it in Inventory → R). Leave a box empty for no limit.</p>
    <form bind:this={form} onsubmit={(e) => (e.preventDefault(), saveEdit())} autocomplete="off" class="form-grid">
      <label>Never show more than <input bind:value={f.max_qty} inputmode="numeric" placeholder="no limit" /></label>
      <label>Share of stock, % (for “share”) <input bind:value={f.share_pct} inputmode="numeric" placeholder="equal share" /></label>
      <label>Fixed quantity (for “fixed”) <input bind:value={f.manual_qty} inputmode="numeric" placeholder="0" /></label>
    </form>
    <p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Esc</kbd> Cancel</p>
  </section>
{:else}
  <div class="tabs">
    <button class:on={onlyChanged} onclick={() => (onlyChanged = true)}>Needs updating ({rows.filter((r) => r.changed).length})</button>
    <button class:on={!onlyChanged} onclick={() => (onlyChanged = false)}>All synced listings ({rows.length})</button>
  </div>
  {#key onlyChanged}
    <DataTable
      rows={visible}
      columns={cols}
      label="Channel stock"
      selectable
      bind:selected
      text={(r) => `${r.profile_name} ${r.channel_sku} ${r.product_sku}`}
      onchoose={edit}
      onkey={keys}
      onescape={onback}
      empty={onlyChanged ? "Every channel shows the right quantity." : "No listings take part in stock sync yet. Switch on “sync stock” for an account you ship yourself, and link its listings to your products."}
    >
      {#snippet cell(r: PushLine, c: Column)}
        {#if c.key === "account"}{r.profile_name}
        {:else if c.key === "sku"}<strong>{r.channel_sku}</strong><div class="dim">{r.product_sku} · {MODE[r.mode]}</div>
        {:else if c.key === "avail"}{r.available}
        {:else if c.key === "qty"}
          <strong>{r.qty}</strong>
          {#if r.pushed_qty !== null && r.pushed_qty !== r.qty}<div class="dim">was {r.pushed_qty}</div>{/if}
        {:else if c.key === "last"}
          {#if r.push_error}<span class="badge red" title={r.push_error}>failed</span>
          {:else if r.pushed_at}{when(r.pushed_at)}
          {:else}<span class="dim">never</span>{/if}
        {/if}
      {/snippet}
    </DataTable>
  {/key}
  <p class="hint">
    <span><kbd>Space</kbd> Select · <kbd>A</kbd> All</span><span><kbd>Ctrl+K</kbd> Copy as sku,quantity</span>
    <span><kbd>S</kbd> Sync now</span><span><kbd>U</kbd> Mark updated</span><span><kbd>Enter</kbd>/<kbd>E</kbd> Listing limits</span><span><kbd>H</kbd> Needs updating / all</span>
    <span><kbd>Esc</kbd> Back</span>
  </p>
{/if}

{#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
{#if error}<p class="error" role="alert" style="white-space: pre-line">{error}</p>{/if}
