<script lang="ts">
  // Claims you raise with a channel's support team, from draft to paid.
  import { onMount } from "svelte";
  import { claims, listProfiles, type Claim, type ClaimStatus, type Profile } from "../../lib/ipc";
  import { isoToDmy, rupees } from "../../lib/format";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import ClaimDetail from "./ClaimDetail.svelte";

  let { openId = null, onback }: { openId?: string | null; onback: () => void } = $props();

  let rows = $state<Claim[]>([]);
  let accounts = $state<Profile[]>([]);
  let open = $state<string | null>(null);
  let showClosed = $state(false);
  let error = $state("");

  const CLOSED: ClaimStatus[] = ["paid", "rejected"];
  const LABEL: Record<ClaimStatus, string> = {
    draft: "not sent yet",
    submitted: "sent, waiting",
    approved: "approved, waiting for money",
    rejected: "rejected",
    paid: "paid",
  };
  const d = new Date();
  const today = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

  async function refresh() {
    try {
      [rows, accounts] = await Promise.all([claims(), listProfiles()]);
    } catch (e) {
      error = String(e);
    }
  }
  onMount(() => {
    open = openId;
    void refresh();
  });

  const account = (id: string) => accounts.find((a) => a.id === id)?.name ?? "";
  const visible = $derived(rows.filter((c) => showClosed || !CLOSED.includes(c.status)));
  const waiting = $derived(rows.filter((c) => !CLOSED.includes(c.status)));
  const items = $derived<MenuItem[]>(
    visible.map((c) => {
      const due = c.follow_up_on && c.follow_up_on <= today && !CLOSED.includes(c.status);
      return {
        id: c.id,
        title: `${rupees(c.expected_paise)} · ${c.title}`,
        note: [
          account(c.profile_id),
          LABEL[c.status],
          c.case_ref ? `case ${c.case_ref}` : null,
          c.recovered_paise ? `got ${rupees(c.recovered_paise)}` : null,
          c.follow_up_on ? `${due ? "⚠ follow up was due" : "follow up"} ${isoToDmy(c.follow_up_on)}` : null,
        ]
          .filter(Boolean)
          .join(" · "),
      };
    }),
  );

  function keys(e: KeyboardEvent): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    if (e.key.toLowerCase() === "h") return (showClosed = !showClosed), true;
    return false;
  }
</script>

{#if open}
  <ClaimDetail id={open} accountName={account(rows.find((c) => c.id === open)?.profile_id ?? "")} onback={() => ((open = null), refresh())} />
{:else}
  <h2>Claims</h2>
  <p class="muted">
    {waiting.length} open claim(s) for {rupees(waiting.reduce((s, c) => s + c.expected_paise - c.recovered_paise, 0))}.
  </p>
  {#key showClosed}
    <Menu {items} label="Claims" onchoose={(i) => (open = i.id)} onkey={keys} onescape={onback} />
  {/key}
  {#if rows.length === 0}<p class="muted">No claims yet.</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Open · <kbd>H</kbd> {showClosed ? "Hide" : "Show"} paid and rejected · <kbd>/</kbd> Filter · <kbd>Esc</kbd> Back</p>
{/if}
