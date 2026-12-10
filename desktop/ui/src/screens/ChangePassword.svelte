<script lang="ts">
  import { onMount } from "svelte";
  import { changePassword } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";

  let { onback }: { onback: () => void } = $props();

  let oldPw = $state("");
  let pw = $state("");
  let pw2 = $state("");
  let error = $state("");
  let done = $state(false);
  let busy = $state(false);
  let form: HTMLFormElement | undefined = $state();

  onMount(() => {
    queueMicrotask(() => form?.querySelector("input")?.focus());
    return pushKeys((e) => {
      if (e.key === "Escape") return onback(), true;
      if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
        const fields = Array.from(form?.querySelectorAll("input") ?? []);
        const i = fields.indexOf(e.target);
        if (i < fields.length - 1) fields[i + 1].focus();
        else void submit();
        return true;
      }
      return false;
    });
  });

  async function submit() {
    if (busy) return;
    error = "";
    if (pw.length < 8) return void (error = "Use at least 8 characters.");
    if (pw !== pw2) return void (error = "The two new passwords don't match.");
    busy = true;
    try {
      await changePassword(oldPw, pw);
      oldPw = pw = pw2 = "";
      done = true;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<h2>Change app password</h2>
{#if done}
  <p>Your app password has been changed. Use the new one next time you unlock.</p>
  <p class="hint"><kbd>Esc</kbd> Back</p>
{:else}
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), submit())}>
    <label>Current password <input type="password" bind:value={oldPw} disabled={busy} autocomplete="current-password" /></label>
    <label>New password (at least 8 characters) <input type="password" bind:value={pw} disabled={busy} autocomplete="new-password" /></label>
    <label>New password again <input type="password" bind:value={pw2} disabled={busy} autocomplete="new-password" /></label>
  </form>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Next / Change · <kbd>Esc</kbd> Back</p>
{/if}
