<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { lock, unlock, verifyCode, type Status } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";

  let { ondone, onrestore, needsCode = false }: { ondone: (s: Status) => void; onrestore: () => void; needsCode?: boolean } = $props();

  // Step 1: app password. Step 2 (only with two-step login on): the code from the phone.
  // Read once: App.svelte re-creates this screen when needs_code changes.
  let step = $state<"password" | "code">(untrack(() => needsCode) ? "code" : "password");
  let pw = $state("");
  let code = $state("");
  let error = $state("");
  let busy = $state(false);
  let el: HTMLInputElement | undefined = $state();

  onMount(() => {
    el?.focus();
    return pushKeys((e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r" && step === "password") return onrestore(), true;
      if (e.key === "Escape" && step === "code") return void back(), true;
      return e.key === "Enter" ? (void submit(), true) : false;
    });
  });

  async function focusInput() {
    await tick();
    el?.focus();
  }

  async function back() {
    await lock();
    step = "password";
    code = "";
    error = "";
    void focusInput();
  }

  async function submit() {
    if (busy) return;
    if (step === "password" ? !pw : !code.trim()) return;
    busy = true;
    error = "";
    try {
      const s = step === "password" ? await unlock(pw) : await verifyCode(code.trim());
      pw = "";
      code = "";
      if (s.needs_code) {
        step = "code";
        void focusInput();
      } else if (s.unlocked) {
        ondone(s);
      } else {
        // Too many wrong codes: start again with the password.
        step = "password";
        void focusInput();
      }
    } catch (e) {
      error = String(e);
      pw = "";
      code = "";
      if (step === "code" && String(e).includes("password again")) step = "password";
      void focusInput();
    } finally {
      busy = false;
    }
  }
</script>

{#if step === "password"}
  <h2>Unlock</h2>
  <label>
    App password
    <input bind:this={el} bind:value={pw} type="password" autocomplete="current-password" disabled={busy} />
  </label>
  {#if busy}<p class="muted">Unlocking…</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="muted">Forgot your password? <button type="button" class="link" onclick={onrestore}><kbd>Ctrl+R</kbd> Restore from a backup</button></p>
  <p class="muted small">Orders and stock sync by themselves while the app is unlocked.</p>
  <p class="hint"><kbd>Enter</kbd> Unlock · <kbd>Ctrl+R</kbd> Restore from a backup · <kbd>Esc</kbd> Quit</p>
{:else}
  <h2>Two-step login</h2>
  <label>
    6-digit code from your authenticator app
    <input
      bind:this={el}
      bind:value={code}
      inputmode="numeric"
      autocomplete="one-time-code"
      maxlength="12"
      class="code"
      disabled={busy}
    />
  </label>
  {#if busy}<p class="muted">Checking…</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="muted small">Phone not with you? Type one of your recovery codes instead.</p>
  <p class="hint"><kbd>Enter</kbd> Unlock · <kbd>Esc</kbd> Back to password</p>
{/if}

<style>
  .code { font-size: 1.4rem; letter-spacing: 0.3em; max-width: 12rem; }
</style>
