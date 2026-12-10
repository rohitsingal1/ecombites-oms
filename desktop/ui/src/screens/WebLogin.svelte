<script lang="ts">
  // Browser login (Access from anywhere): app password and two-step code, always both.
  import { onMount } from "svelte";
  import { webLogin } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";

  let { ondone, message = "" }: { ondone: () => void; message?: string } = $props();

  let pw = $state("");
  let code = $state("");
  let error = $state("");
  let busy = $state(false);
  let el: HTMLInputElement | undefined = $state();

  onMount(() => {
    el?.focus();
    return pushKeys((e) => (e.key === "Enter" ? (void submit(), true) : e.key === "Escape"));
  });

  async function submit() {
    if (busy || !pw || !code.trim()) return;
    busy = true;
    error = "";
    try {
      await webLogin(pw, code.trim());
      pw = "";
      code = "";
      ondone();
    } catch (e) {
      error = String(e);
      code = "";
    } finally {
      busy = false;
    }
  }
</script>

<h2>Log in</h2>
{#if message && !error}<p class="muted">{message}</p>{/if}
<label>
  App password
  <input bind:this={el} bind:value={pw} type="password" autocomplete="current-password" disabled={busy} />
</label>
<label>
  6-digit code from your authenticator app
  <input bind:value={code} inputmode="numeric" autocomplete="one-time-code" maxlength="12" disabled={busy} />
</label>
<button class="btn primary" onclick={submit} disabled={busy || !pw || !code.trim()}>{busy ? "Checking…" : "Log in"}</button>
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="muted small">This connects to ecombites OMS running on your main computer. It works while that computer is on and the app is open.</p>
