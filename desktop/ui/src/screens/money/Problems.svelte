<script lang="ts">
  // Money the channels may owe you, found by the money check. Pick one or more, then claim
  // them (the claim text is written for you) or dismiss what isn't worth chasing.
  import { onMount } from "svelte";
  import {
    createClaim,
    dismissProblems,
    listProfiles,
    problems,
    reopenProblem,
    runMoneyCheck,
    type Problem,
    type ProblemStatus,
    type Profile,
    type RunSummary,
  } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { isoToDmy, rupees } from "../../lib/format";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import ReconSettingsView from "./ReconSettings.svelte";

  let { onback, onclaim }: { onback: () => void; onclaim: (claimId: string) => void } = $props();

  let rows = $state<Problem[]>([]);
  let accounts = $state<Profile[]>([]);
  let show = $state<ProblemStatus>("open");
  let selected = $state<string[]>([]);
  let detail = $state<Problem | null>(null);
  let settings = $state(false);
  let summary = $state<RunSummary | null>(null);
  let busy = $state(false);
  let error = $state("");

  async function refresh() {
    try {
      [rows, accounts] = await Promise.all([problems(null), listProfiles()]);
      selected = selected.filter((id) => rows.some((r) => r.id === id && r.status === show));
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  const account = (id: string) => accounts.find((a) => a.id === id)?.name ?? "";
  const visible = $derived(rows.filter((r) => r.status === show));
  const total = (rs: Problem[]) => rs.reduce((s, r) => s + r.amount_paise, 0);
  const counts = $derived({
    open: rows.filter((r) => r.status === "open"),
    claimed: rows.filter((r) => r.status === "claimed"),
    resolved: rows.filter((r) => r.status === "resolved"),
    dismissed: rows.filter((r) => r.status === "dismissed"),
  });
  const items = $derived<MenuItem[]>(
    visible.map((r) => ({
      id: r.id,
      title: `${selected.includes(r.id) ? "✓ " : ""}${rupees(r.amount_paise)} · ${r.title}`,
      note: [account(r.profile_id), r.channel_order_id, r.channel_sku].filter(Boolean).join(" · "),
    })),
  );

  async function run() {
    if (busy) return;
    busy = true;
    error = "";
    try {
      summary = await runMoneyCheck();
      await refresh();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  /** The selection, or the current row if nothing is selected. */
  const targets = (cur: string | undefined) => (selected.length ? [...selected] : cur ? [cur] : []);

  async function claim(ids: string[]) {
    if (!ids.length) return;
    error = "";
    try {
      const c = await createClaim(ids, null);
      selected = [];
      onclaim(c.id);
    } catch (e) {
      error = String(e);
    }
  }

  async function act(f: () => Promise<void>) {
    error = "";
    try {
      await f();
      selected = [];
      detail = null;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function setTab(s: ProblemStatus) {
    show = s;
    selected = [];
  }

  function keys(e: KeyboardEvent, cur: MenuItem | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    const k = e.key.toLowerCase();
    const tabs: Record<string, ProblemStatus> = { "1": "open", "2": "claimed", "3": "resolved", "4": "dismissed" };
    if (tabs[k]) return setTab(tabs[k]), true;
    if (k === "r") return void run(), true;
    if (k === "s") return (settings = true), true;
    if (!cur) return false;
    if (e.key === " " && show === "open") {
      selected = selected.includes(cur.id) ? selected.filter((x) => x !== cur.id) : [...selected, cur.id];
      return true;
    }
    if (k === "a" && show === "open") return (selected = visible.map((r) => r.id)), true;
    if (k === "c" && show === "open") return void claim(targets(cur.id)), true;
    if (k === "d" && show === "open") return void act(() => dismissProblems(targets(cur.id))), true;
    if (k === "o" && show === "dismissed") return void act(() => reopenProblem(cur.id)), true;
    return false;
  }

  // Detail view keys (the list's Menu is unmounted while it shows).
  $effect(() => {
    const d = detail;
    if (!d) return;
    return pushKeys((e) => {
      const k = e.key.toLowerCase();
      if (e.key === "Escape") return (detail = null), true;
      if (k === "c" && d.status === "open") return void claim([d.id]), true;
      if (k === "d" && d.status === "open") return void act(() => dismissProblems([d.id])), true;
      if (k === "o" && d.status === "dismissed") return void act(() => reopenProblem(d.id)), true;
      if (k === "v" && d.claim_id) return onclaim(d.claim_id), true;
      return false;
    });
  });
</script>

{#if settings}
  <ReconSettingsView onback={() => (settings = false)} />
{:else if detail}
  {@const d = detail}
  <h2>{d.title}</h2>
  <p class="muted">{account(d.profile_id)}{d.channel_order_id ? ` · order ${d.channel_order_id}` : ""}{d.channel_sku ? ` · ${d.channel_sku}` : ""} · found {isoToDmy(d.detected_on)}</p>
  <dl>
    <dt>Expected</dt><dd>{rupees(d.expected_paise)}</dd>
    <dt>Seen</dt><dd>{rupees(d.actual_paise)}</dd>
    <dt>You may be owed</dt><dd><strong>{rupees(d.amount_paise)}</strong></dd>
  </dl>
  <p class="explain">{d.explanation}</p>
  <p class="hint">
    {#if d.status === "open"}<kbd>C</kbd> Claim · <kbd>D</kbd> Dismiss ·{/if}
    {#if d.status === "dismissed"}<kbd>O</kbd> Reopen ·{/if}
    {#if d.claim_id}<kbd>V</kbd> View its claim ·{/if}
    <kbd>Esc</kbd> Back
  </p>
{:else}
  <h2>Money channels may owe you</h2>
  <p class="muted">
    Orders checked against fee rules, payments and returns.
  </p>
  <p class="tabs">
    <span class:on={show === "open"}><kbd>1</kbd> Open ({counts.open.length} · {rupees(total(counts.open))})</span>
    <span class:on={show === "claimed"}><kbd>2</kbd> Claimed ({counts.claimed.length})</span>
    <span class:on={show === "resolved"}><kbd>3</kbd> Resolved ({counts.resolved.length})</span>
    <span class:on={show === "dismissed"}><kbd>4</kbd> Dismissed ({counts.dismissed.length})</span>
  </p>
  {#if busy}<p class="muted" aria-live="polite">Checking…</p>{/if}
  {#if summary && !busy}
    <p class="muted" aria-live="polite">
      Checked {summary.lines_checked} order line(s){summary.lines_skipped ? `; ${summary.lines_skipped} skipped (product not linked, or nothing charged yet)` : ""}.
      {summary.new_problems} new, {summary.cleared} sorted themselves out.
    </p>
  {/if}
  {#if selected.length}<p><strong>{selected.length} selected · {rupees(total(rows.filter((r) => selected.includes(r.id))))}</strong></p>{/if}
  {#key show}
    <Menu {items} label="Problems" onchoose={(i) => (detail = rows.find((r) => r.id === i.id) ?? null)} onkey={keys} onescape={onback} />
  {/key}
  {#if rows.length === 0 && !busy}
    <p class="muted">Nothing found yet. Press <kbd>R</kbd> to run the check. It needs orders and payments, which arrive with file import or sync.</p>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint">
    <kbd>Enter</kbd> Details · <kbd>R</kbd> Run the check now ·
    {#if show === "open"}<kbd>Space</kbd> Select · <kbd>A</kbd> Select all · <kbd>C</kbd> Claim · <kbd>D</kbd> Dismiss ·{/if}
    {#if show === "dismissed"}<kbd>O</kbd> Reopen ·{/if}
    <kbd>S</kbd> Settings · <kbd>Esc</kbd> Back
  </p>
{/if}

<style>
  .tabs { display: flex; flex-wrap: wrap; gap: 0.4rem 1.2rem; color: var(--muted); }
  .tabs .on { color: var(--fg); font-weight: 600; }
  dl { display: grid; grid-template-columns: max-content auto; gap: 0.3rem 1.2rem; }
  dt { color: var(--muted); }
  dd { margin: 0; }
  .explain { max-width: 46rem; background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: 0.7rem 1rem; }
</style>
