<script lang="ts">
  import type { Stage } from "../../lib/ipc";
  let { stage }: { stage: Stage } = $props();
  const L: Record<Stage, [string, string]> = {
    new: ["New", "blue"],
    picking: ["On picklist", "amber"],
    packed: ["Packed", "amber"],
    ready: ["Ready to ship", "green"],
    dispatched: ["Dispatched", ""],
    done: ["Complete", ""],
    cancelled: ["Cancelled", "red"],
  };
</script>

<span class="badge {L[stage][1]}">{L[stage][0]}</span>
