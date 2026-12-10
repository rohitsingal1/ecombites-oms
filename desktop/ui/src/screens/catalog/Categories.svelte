<script lang="ts">
  import { onMount } from "svelte";
  import { addCategory, catalog, deleteCategory, type CatalogData, type Category } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import Confirm from "../../lib/Confirm.svelte";

  let { onback }: { onback: () => void } = $props();

  let data = $state<CatalogData | null>(null);
  let adding = $state(false);
  let name = $state("");
  let confirm = $state<Category | null>(null);
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  async function refresh() {
    try {
      data = await catalog();
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  $effect(() => {
    if (!adding) return;
    queueMicrotask(() => form?.querySelector("input")?.focus());
    return pushKeys(formKeys({ form: () => form, save: () => void add(), back: () => (adding = false) }));
  });

  async function add() {
    error = "";
    try {
      await addCategory(name);
      name = "";
      await refresh();
      queueMicrotask(() => form?.querySelector("input")?.focus());
    } catch (e) {
      error = String(e);
    }
  }

  async function remove(c: Category) {
    confirm = null;
    try {
      await deleteCategory(c.id);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  const count = (id: string) => data?.products.filter((p) => p.category_id === id).length ?? 0;
  const items = $derived<MenuItem[]>([
    { id: "__new", title: "Add categories", key: "n" },
    ...(data?.categories ?? []).map((c) => ({ id: c.id, title: c.name, note: `${count(c.id)} product(s)` })),
  ]);

  function extraKeys(e: KeyboardEvent, cur: MenuItem | undefined): boolean {
    if (e.key === "Delete" && cur && cur.id !== "__new") {
      confirm = data?.categories.find((c) => c.id === cur.id) ?? null;
      return true;
    }
    return false;
  }
</script>

<h2>Categories</h2>
<p class="muted">Group products the way channels charge commission.</p>

{#if adding}
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), add())} autocomplete="off">
    <label>New category name <input bind:value={name} /></label>
  </form>
  <p class="hint"><kbd>Enter</kbd> Add (then type the next one) · <kbd>Esc</kbd> Done</p>
  <ul class="list">{#each data?.categories ?? [] as c (c.id)}<li>{c.name}</li>{/each}</ul>
{:else if data}
  <Menu {items} label="Categories" onchoose={(i) => i.id === "__new" && (adding = true)} onkey={extraKeys} onescape={onback} />
  <p class="hint"><kbd>N</kbd> Add · <kbd>Delete</kbd> Delete · <kbd>Esc</kbd> Back</p>
{/if}

{#if confirm}
  {@const c = confirm}
  <Confirm
    question={`Delete the category "${c.name}"?`}
    detail={count(c.id) ? `${count(c.id)} product(s) will have no category, and its commission rates are deleted too.` : "Its commission rates are deleted too."}
    onyes={() => remove(c)}
    onno={() => (confirm = null)}
  />
{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

<style>
  .list { color: var(--muted); columns: 2; max-width: 28rem; }
</style>
