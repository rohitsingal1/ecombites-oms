<script lang="ts">
  import { onMount } from "svelte";
  import { createPassword, type Status } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";

  let { ondone, onrestore }: { ondone: (s: Status) => void; onrestore: () => void } = $props();

  let pw = $state("");
  let pw2 = $state("");
  let error = $state("");
  let busy = $state(false);
  let first: HTMLInputElement | undefined = $state();
  let second: HTMLInputElement | undefined = $state();

  onMount(() => {
    first?.focus();
    return pushKeys((e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r") return onrestore(), true;
      if (e.key === "Enter") {
        if (document.activeElement === first) return second?.focus(), true;
        return void submit(), true;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") return void submit(), true;
      return false;
    });
  });

  async function submit() {
    if (busy) return;
    error = "";
    if (pw.length < 8) return void (error = "Use at least 8 characters.");
    if (pw !== pw2) return void (error = "The two passwords don't match.");
    busy = true;
    try {
      const s = await createPassword(pw);
      pw = pw2 = "";
      ondone(s);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<h2>Welcome. Choose an app password</h2>
<p class="muted">
  It locks all your data on this computer and is never sent anywhere.
  Once a day the app checks for a new version; that only sends a random id, the version and your
  operating system, so we can count copies in use. You can switch it off in Settings.
</p>
<p class="warn">
  Write it down somewhere safe. If you forget it, there is no way to recover your data — not even
  for us.
</p>
<label>
  App password (at least 8 characters)
  <input bind:this={first} bind:value={pw} type="password" autocomplete="new-password" disabled={busy} />
</label>
<label>
  Type it again
  <input bind:this={second} bind:value={pw2} type="password" autocomplete="new-password" disabled={busy} />
</label>
{#if busy}<p class="muted">Setting up… (this takes a second; the password is being hardened)</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="muted">Moving from another computer? <button type="button" class="link" onclick={onrestore}><kbd>Ctrl+R</kbd> Restore from a backup</button></p>
<p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Ctrl+R</kbd> Restore from a backup</p>
