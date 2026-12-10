<script lang="ts">
  import { onMount } from "svelte";
  import { claims, updateClaim, type Claim, type ClaimForm, type ClaimStatus } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { isoToDmy, paiseInput, rupees } from "../../lib/format";

  let { id, accountName, onback }: { id: string; accountName: string; onback: () => void } = $props();

  let claim = $state<Claim | null>(null);
  let f = $state<ClaimForm>({ status: null, case_ref: "", recovered: "", submitted_on: "", follow_up_on: "" });
  let saved = $state("");
  let note = $state("");
  let error = $state("");
  let warn = $state(false);
  let form: HTMLFormElement | undefined = $state();
  let text: HTMLTextAreaElement | undefined = $state();

  const STATUS: { v: ClaimStatus; label: string }[] = [
    { v: "draft", label: "Not sent yet" },
    { v: "submitted", label: "Sent to the channel" },
    { v: "approved", label: "Approved (waiting for the money)" },
    { v: "paid", label: "Paid" },
    { v: "rejected", label: "Rejected" },
  ];

  function fill(c: Claim) {
    claim = c;
    f = {
      status: c.status,
      case_ref: c.case_ref ?? "",
      recovered: c.recovered_paise ? paiseInput(c.recovered_paise) : "",
      submitted_on: c.submitted_on ?? "",
      follow_up_on: c.follow_up_on ?? "",
    };
    saved = JSON.stringify(f);
  }

  onMount(() => {
    claims()
      .then((all) => {
        const c = all.find((x) => x.id === id);
        if (c) fill(c);
        else error = "Claim not found.";
      })
      .catch((e) => (error = String(e)));
    const keys = formKeys({ form: () => form, save: () => void save(), back: onback, dirty: () => JSON.stringify(f) !== saved, onwarn: (w) => (warn = w) });
    return pushKeys((e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") return void copy(), true;
      return keys(e);
    });
  });

  async function copy() {
    if (!claim) return;
    note = "";
    try {
      await navigator.clipboard.writeText(claim.details);
      note = "Claim text copied. Paste it into the channel's support form.";
    } catch {
      // Clipboard not allowed here: select the text so Ctrl+C works.
      text?.focus();
      text?.select();
      note = "Text selected. Press Ctrl+C to copy it.";
    }
  }

  async function save() {
    error = "";
    note = "";
    try {
      fill(await updateClaim(id, f));
      note = f.status === "rejected" ? "Saved. Its problems are open again; dismiss them if you won't try again." : "Saved.";
    } catch (e) {
      error = String(e);
    }
  }
</script>

{#if claim}
  <h2>{claim.title}</h2>
  <p class="muted">
    {accountName} · claimed {rupees(claim.expected_paise)} for {claim.problem_ids.length} problem(s)
    {#if claim.submitted_on} · sent {isoToDmy(claim.submitted_on)}{/if}
  </p>

  <label class="text">
    Claim text, ready to send
    <textarea bind:this={text} readonly value={claim.details} rows={Math.min(12, claim.details.split("\n").length + 1)}></textarea>
  </label>
  <button type="button" class="link" onclick={copy}><kbd>Ctrl+K</kbd> Copy the claim text</button>

  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    <label>
      Status
      <select bind:value={f.status}>
        {#each STATUS as s (s.v)}<option value={s.v}>{s.label}</option>{/each}
      </select>
    </label>
    <label>Channel's case / ticket number <input bind:value={f.case_ref} spellcheck="false" /></label>
    <div class="two">
      <label>Sent on <input type="date" bind:value={f.submitted_on} /></label>
      <label>Follow up on <input type="date" bind:value={f.follow_up_on} /></label>
    </div>
    <label>Amount paid back so far (₹) <input bind:value={f.recovered} inputmode="decimal" placeholder="0" /></label>
  </form>
  <p class="muted small">Marking it Approved or Paid closes its problems. Rejected puts them back in the open list.</p>
{/if}

{#if note}<p class="muted" aria-live="polite">{note}</p>{/if}
{#if warn}<p class="warn">You have unsaved changes. <kbd>Esc</kbd> again to discard, <kbd>Ctrl+S</kbd> to save.</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint"><kbd>Ctrl+K</kbd> Copy text · <kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Back</p>

<style>
  .text { max-width: 46rem; }
  textarea { font: inherit; font-size: 0.9rem; width: 100%; padding: 0.5rem; border: 1px solid var(--line); border-radius: 6px; background: var(--panel); color: var(--fg); resize: vertical; }
  button.link { width: auto; color: var(--accent); padding: 0.2rem 0; margin-bottom: 1rem; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; max-width: 28rem; }
  .small { font-size: 0.85rem; max-width: 40rem; }
</style>
