<script lang="ts">
  // Restore a backup file: pick it, give its backup password and a new app password.
  // Works on the first-run screen, when the app password is forgotten, and from Home.
  import { onMount } from "svelte";
  import { pickBackupFile, restoreBackup, type PickedBackup, type RestoreOutcome, type Status } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import Confirm from "../../lib/Confirm.svelte";

  let {
    replacing,
    onback,
    ondone,
  }: { replacing: boolean; onback: () => void; ondone: (s: Status) => void } = $props();

  let picked = $state<PickedBackup | null>(null);
  let bpw = $state("");
  let apw = $state("");
  let apw2 = $state("");
  let busy = $state(false);
  let asking = $state(false);
  let outcome = $state<RestoreOutcome | null>(null);
  let error = $state("");
  let f1: HTMLInputElement | undefined = $state();
  let f2: HTMLInputElement | undefined = $state();
  let f3: HTMLInputElement | undefined = $state();

  const when = (iso: string) =>
    new Date(iso).toLocaleString("en-IN", { dateStyle: "medium", timeStyle: "short" });

  onMount(() =>
    pushKeys((e) => {
      if (busy) return true;
      if (outcome) {
        if (e.key === "Enter" || e.key === "Escape") ondone(outcome.status);
        return true;
      }
      if (e.key === "Escape") return onback(), true;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") return void pick(), true;
      if (!picked) {
        if (e.key === "Enter") return void pick(), true;
        return false;
      }
      if (e.key === "Enter") {
        const order = [f1, f2, f3];
        const i = order.findIndex((x) => x === document.activeElement);
        if (i >= 0 && i < 2) return order[i + 1]?.focus(), true;
        return start(), true;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") return start(), true;
      return false;
    }),
  );

  async function pick() {
    error = "";
    busy = true;
    try {
      const p = await pickBackupFile();
      if (p) {
        picked = p;
        queueMicrotask(() => f1?.focus());
      }
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function start() {
    error = "";
    if (!bpw) return void (error = "Type the backup password.");
    if (apw.length < 8) return void (error = "Use at least 8 characters for the new app password.");
    if (apw !== apw2) return void (error = "The two new app passwords don't match.");
    if (replacing) asking = true;
    else void run();
  }

  async function run() {
    asking = false;
    if (!picked) return;
    busy = true;
    try {
      outcome = await restoreBackup(picked.path, bpw, apw);
      bpw = apw = apw2 = "";
    } catch (e) {
      error = String(e);
      bpw = "";
      queueMicrotask(() => f1?.focus());
    } finally {
      busy = false;
    }
  }
</script>

<h2>Restore from a backup</h2>
{#if outcome}
  <p class="ok">✓ Restored. {outcome.accounts} channel account(s) are back.</p>
  {#if outcome.keys_not_restored}
    <p class="warn">{outcome.keys_not_restored} key(s) could not be saved on this computer. Open Channel accounts and enter them again.</p>
  {/if}
  {#if outcome.previous_folder}
    <p class="muted">The data that was here before is kept, untouched, in <code>{outcome.previous_folder}</code>. Delete that folder yourself once you're sure you don't need it.</p>
  {/if}
  <p class="muted">From now on, unlock with the new app password you just chose.</p>
  <p class="hint"><kbd>Enter</kbd> Continue</p>
{:else}
  <p class="muted">
    You need the <code>.ecbackup</code> file and the backup password chosen when it was made. You will also choose a new
    app password for this computer.
  </p>
  {#if replacing}
    <p class="warn">This replaces what is in the app now with the backup. The current data is moved aside, not deleted.</p>
  {/if}
  {#if !picked}
    <button class="active" onclick={pick} disabled={busy}><kbd>Enter</kbd> Choose the backup file…</button>
  {:else}
    <div class="card">
      <strong>{picked.path.split(/[\\/]/).pop()}</strong>
      <p class="muted small">Made {when(picked.info.created_at)} · app version {picked.info.app_version}</p>
    </div>
    <label>
      Backup password
      <input bind:this={f1} bind:value={bpw} type="password" autocomplete="off" disabled={busy} />
    </label>
    <label>
      New app password for this computer (at least 8 characters)
      <input bind:this={f2} bind:value={apw} type="password" autocomplete="new-password" disabled={busy} />
    </label>
    <label>
      Type the new app password again
      <input bind:this={f3} bind:value={apw2} type="password" autocomplete="new-password" disabled={busy} />
    </label>
  {/if}
  {#if busy}<p class="muted" aria-live="polite">{picked ? "Decrypting and restoring… (a few seconds)" : "Choose the file…"}</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if asking}
    <Confirm
      question="Replace the current data with this backup?"
      detail="The current data is moved to a separate folder, not deleted. You'll unlock with the new app password."
      onyes={() => void run()}
      onno={() => (asking = false)}
    />
  {/if}
  <p class="hint">
    {#if picked}<kbd>Enter</kbd> Next / Restore · <kbd>Ctrl+O</kbd> Choose another file ·{/if}
    <kbd>Esc</kbd> Back
  </p>
{/if}

<style>
  code { word-break: break-all; }
  .small { font-size: 0.85rem; margin: 0.2rem 0 0; }
  button.active { width: auto; margin: 0.5rem 0 1rem; }
</style>
