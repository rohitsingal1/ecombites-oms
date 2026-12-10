<script lang="ts">
  import { onMount } from "svelte";
  import { addWarehouse, catalog, listProfiles, type CatalogData, type Profile } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";

  let { onback }: { onback: () => void } = $props();

  let data = $state<CatalogData | null>(null);
  let accounts = $state<Profile[]>([]);
  let adding = $state(false);
  let name = $state("");
  let stateCode = $state("");
  let pincode = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  async function refresh() {
    try {
      [data, accounts] = await Promise.all([catalog(), listProfiles()]);
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  $effect(() => {
    if (!adding) return;
    queueMicrotask(() => form?.querySelector("input")?.focus());
    return pushKeys(formKeys({ form: () => form, save: () => void save(), back: () => (adding = false) }));
  });

  async function save() {
    error = "";
    try {
      await addWarehouse(name, stateCode, pincode);
      adding = false;
      name = stateCode = pincode = "";
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  const items = $derived<MenuItem[]>([
    { id: "__new", title: "Add your own warehouse", key: "n" },
    ...(data?.warehouses ?? []).map((w) => ({
      id: w.id,
      title: w.name,
      note:
        w.kind === "own"
          ? ["your warehouse", w.pincode ? `PIN ${w.pincode}` : null].filter(Boolean).join(" · ")
          : `fulfilment centre of ${accounts.find((a) => a.id === w.profile_id)?.name ?? "a channel account"}`,
    })),
  ]);
</script>

<h2>Warehouses</h2>
<p class="muted">
  Where stock ships from. Channel centres (e.g. BLR7) are added automatically.
</p>

{#if adding}
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    <label>Name <input bind:value={name} placeholder="e.g. Main godown" /></label>
    <label>GST state code <input bind:value={stateCode} placeholder="e.g. 07 for Delhi" inputmode="numeric" /></label>
    <label>PIN code <input bind:value={pincode} inputmode="numeric" /></label>
  </form>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Cancel</p>
{:else if data}
  <Menu {items} label="Warehouses" onchoose={(i) => i.id === "__new" && (adding = true)} onescape={onback} />
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>N</kbd> Add · <kbd>Esc</kbd> Back</p>
{/if}
