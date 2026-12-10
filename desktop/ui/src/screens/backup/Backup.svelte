<script lang="ts">
  // Make an encrypted backup file of everything: orders, catalogue, rules, claims and channel keys.
  import { onMount } from "svelte";
  import { createBackup } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";

  let { onback, onrestore }: { onback: () => void; onrestore: () => void } = $props();

  let pw = $state("");
  let pw2 = $state("");
  let busy = $state(false);
  let saved = $state("");
  let error = $state("");
  let first: HTMLInputElement | undefined = $state();
  let second: HTMLInputElement | undefined = $state();

  onMount(() => {
    first?.focus();
    return pushKeys((e) => {
      if (busy) return true;
      if (e.key === "Escape") return onback(), true;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r") return onrestore(), true;
      if (e.key === "Enter") {
        if (document.activeElement === first) return second?.focus(), true;
        return void save(), true;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") return void save(), true;
      return false;
    });
  });

  async function save() {
    if (busy) return;
    error = "";
    saved = "";
    if (pw.length < 8) return void (error = "Use at least 8 characters for the backup password.");
    if (pw !== pw2) return void (error = "The two passwords don't match.");
    busy = true;
    try {
      const path = await createBackup(pw);
      if (path) {
        saved = path;
        pw = pw2 = "";
      }
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<h2>Backup</h2>
<p class="muted">
  One encrypted file with everything, to move computers or recover your data.
</p>
<div class="card info">
  <ul>
    <li>Choose a <strong>backup password</strong>. It can differ from your app password. Without it the file is useless — to anyone, including us.</li>
    <li>Keep the file <strong>off this computer</strong>: a pen drive, or your own cloud drive.</li>
    <li>Make a fresh backup after big changes (new channel keys, a month's imports).</li>
  </ul>
</div>
<label>
  Backup password (at least 8 characters)
  <input bind:this={first} bind:value={pw} type="password" autocomplete="new-password" disabled={busy} />
</label>
<label>
  Type it again
  <input bind:this={second} bind:value={pw2} type="password" autocomplete="new-password" disabled={busy} />
</label>
{#if busy}<p class="muted" aria-live="polite">Choose where to save it… then encrypting (a few seconds).</p>{/if}
{#if saved}<p class="ok" aria-live="polite">✓ Backup saved to <code>{saved}</code></p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Ctrl+R</kbd> Restore from a backup instead · <kbd>Esc</kbd> Back</p>

<style>
  .info ul { margin: 0; padding-left: 1.2rem; }
  .info li { margin: 0.25rem 0; }
  code { word-break: break-all; }
</style>
