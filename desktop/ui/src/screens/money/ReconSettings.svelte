<script lang="ts">
  import { onMount } from "svelte";
  import { reconSettings, saveReconSettings, type ReconSettingsForm } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { paiseInput } from "../../lib/format";

  let { onback }: { onback: () => void } = $props();

  let f = $state<ReconSettingsForm>({ threshold: "", payment_wait_days: "", return_wait_days: "" });
  let note = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  onMount(() => {
    reconSettings()
      .then((s) => {
        f = { threshold: paiseInput(s.threshold_paise), payment_wait_days: String(s.payment_wait_days), return_wait_days: String(s.return_wait_days) };
        queueMicrotask(() => form?.querySelector("input")?.focus());
      })
      .catch((e) => (error = String(e)));
    return pushKeys(formKeys({ form: () => form, save: () => void save(), back: onback }));
  });

  async function save() {
    error = "";
    note = "";
    try {
      await saveReconSettings(f);
      note = "Saved. Run the check again to apply.";
    } catch (e) {
      error = String(e);
    }
  }
</script>

<h2>Money check settings</h2>
<form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
  <label>
    Ignore differences up to (₹ per order line)
    <input bind:value={f.threshold} inputmode="decimal" />
  </label>
  <p class="muted small">Small rounding differences aren't worth a claim.</p>
  <label>
    Count an order as unpaid after (days from the order date)
    <input bind:value={f.payment_wait_days} inputmode="numeric" />
  </label>
  <label>
    Count a return as not received after (days from when it started)
    <input bind:value={f.return_wait_days} inputmode="numeric" />
  </label>
  <p class="muted small">Check each channel's own time limits for raising claims; claim well before they run out.</p>
</form>
{#if note}<p class="muted">{note}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint"><kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Back</p>

<style>
  .small { font-size: 0.85rem; max-width: 40rem; margin-top: -0.5rem; }
</style>
