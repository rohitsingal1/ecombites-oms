<script lang="ts">
  // On/off switch for settings. A real checkbox underneath (role="switch"), so Space toggles,
  // Tab reaches it, forms and screen readers understand it. Use this instead of checkboxes;
  // only row selection in DataTable keeps a checkbox.
  let {
    checked = $bindable(false),
    label,
    hint = "",
    disabled = false,
  }: { checked?: boolean; label: string; hint?: string; disabled?: boolean } = $props();
</script>

<label class="toggle" class:off={disabled}>
  <span class="text">
    {label}
    {#if hint}<span class="hint-text">{hint}</span>{/if}
  </span>
  <input type="checkbox" role="switch" bind:checked {disabled} aria-checked={checked} />
</label>

<style>
  .toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.55rem 0;
    border-bottom: 1px solid var(--line);
    color: var(--fg);
    cursor: pointer;
    max-width: 32rem;
    margin: 0;
    font-size: 0.92rem;
    font-weight: 500;
  }
  .toggle.off { opacity: 0.6; cursor: default; }
  .text { display: flex; flex-direction: column; }
  .hint-text { color: var(--muted); font-size: 0.82rem; }
  input {
    appearance: none;
    flex: none;
    width: 2.4rem;
    height: 1.35rem;
    margin: 0;
    padding: 0;
    border: 0;
    border-radius: 999px;
    background: var(--line-strong);
    position: relative;
    cursor: inherit;
    transition: background 0.15s;
  }
  input::after {
    content: "";
    position: absolute;
    top: 0.15rem;
    left: 0.15rem;
    width: 1.05rem;
    height: 1.05rem;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.3);
    transition: transform 0.15s;
  }
  input:focus { box-shadow: none; }
  input:checked { background: var(--accent); }
  input:checked::after { transform: translateX(1.05rem); }
  input:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  @media (prefers-reduced-motion: reduce) {
    input, input::after { transition: none; }
  }
</style>
