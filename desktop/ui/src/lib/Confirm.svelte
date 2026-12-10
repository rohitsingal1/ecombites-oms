<script lang="ts">
  // A yes/no question that takes every key while it shows: Y = yes, N or Esc = no.
  import { onMount } from "svelte";
  import { pushKeys } from "./keys";

  let { question, detail = "", onyes, onno }: { question: string; detail?: string; onyes: () => void; onno: () => void } = $props();

  onMount(() =>
    pushKeys((e) => {
      const k = e.key.toLowerCase();
      if (k === "y") onyes();
      else if (k === "n" || k === "escape") onno();
      return true;
    }),
  );
</script>

<div class="confirm" role="alertdialog" aria-label={question}>
  <strong>{question}</strong>
  {#if detail}<p class="muted">{detail}</p>{/if}
  <p><kbd>Y</kbd> Yes · <kbd>N</kbd> No</p>
</div>
