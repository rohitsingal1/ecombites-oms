<script lang="ts">
  // The unlocked app: sidebar navigation (Alt + letter from anywhere), F2 quick find, and the
  // screen area. Esc on a top-level screen comes back to the dashboard; Esc there asks to quit.
  import { onMount, untrack } from "svelte";
  import type { Status, Stage } from "../lib/ipc";
  import { pushKeys, setFallback } from "../lib/keys";
  import Icon from "../lib/Icon.svelte";
  import QuickFind from "./QuickFind.svelte";
  import Dashboard from "./Dashboard.svelte";
  import Profiles from "./Profiles.svelte";
  import ProfileEdit from "./ProfileEdit.svelte";
  import SetupGuide from "./SetupGuide.svelte";
  import ChangePassword from "./ChangePassword.svelte";
  import Catalog from "./catalog/Catalog.svelte";
  import FeeRules from "./rules/FeeRules.svelte";
  import Problems from "./money/Problems.svelte";
  import Claims from "./money/Claims.svelte";
  import Backup from "./backup/Backup.svelte";
  import Restore from "./backup/Restore.svelte";
  import Orders from "./orders/Orders.svelte";
  import OrderDetail from "./orders/OrderDetail.svelte";
  import NewOrder from "./orders/NewOrder.svelte";
  import PackStation from "./orders/PackStation.svelte";
  import Picklists from "./orders/Picklists.svelte";
  import Returns from "./returns/Returns.svelte";
  import Inventory from "./stock/Inventory.svelte";
  import Purchases from "./stock/Purchases.svelte";
  import ChannelStock from "./stock/ChannelStock.svelte";
  import Settings from "./Settings.svelte";
  import NoticeBar from "../lib/NoticeBar.svelte";
  import { autoSyncStatus, checkForUpdate, inWeb, openHelp, syncLabel, type AutoSyncStatus } from "../lib/ipc";

  let { status, onlock, onstatus }: { status: Status; onlock: () => void; onstatus: (s: Status) => void } = $props();

  type View =
    | { kind: "home" }
    | { kind: "orders"; stage: Stage | "late" | null }
    | { kind: "order"; id: string; from: View }
    | { kind: "new-order" }
    | { kind: "pack" }
    | { kind: "picklists" }
    | { kind: "returns"; orderId: string | null; returnId: string | null }
    | { kind: "inventory" }
    | { kind: "purchases" }
    | { kind: "channel-stock" }
    | { kind: "profiles" }
    | { kind: "edit"; id: string | null }
    | { kind: "guide"; channel: string | null; from: View }
    | { kind: "password" }
    | { kind: "settings" }
    | { kind: "catalog" }
    | { kind: "rules" }
    | { kind: "problems" }
    | { kind: "claims"; open: string | null }
    | { kind: "backup" }
    | { kind: "restore" };

  let view = $state<View>({ kind: "home" });
  let finding = $state(false);
  /** bumps to remount the current screen when its nav item is chosen again */
  let gen = $state(0);

  interface NavItem { id: string; label: string; key: string; icon: string; go: () => View | null }
  const NAV: { group: string; items: NavItem[] }[] = [
    { group: "", items: [{ id: "home", label: "Dashboard", key: "d", icon: "home", go: () => ({ kind: "home" }) }] },
    {
      group: "Orders",
      items: [
        { id: "orders", label: "Orders", key: "o", icon: "orders", go: () => ({ kind: "orders", stage: null }) },
        { id: "pack", label: "Pack & ship", key: "k", icon: "box", go: () => ({ kind: "pack" }) },
        { id: "picklists", label: "Picklists", key: "p", icon: "pick", go: () => ({ kind: "picklists" }) },
        { id: "returns", label: "Returns", key: "r", icon: "returns", go: () => ({ kind: "returns", orderId: null, returnId: null }) },
      ],
    },
    {
      group: "Stock",
      items: [
        { id: "inventory", label: "Inventory", key: "i", icon: "stock", go: () => ({ kind: "inventory" }) },
        { id: "purchases", label: "Purchases", key: "u", icon: "purchase", go: () => ({ kind: "purchases" }) },
        { id: "channel-stock", label: "Channel stock", key: "y", icon: "sync", go: () => ({ kind: "channel-stock" }) },
      ],
    },
    {
      group: "Catalogue",
      items: [
        { id: "catalog", label: "Products", key: "t", icon: "catalog", go: () => ({ kind: "catalog" }) },
        { id: "rules", label: "Fee rules", key: "f", icon: "rules", go: () => ({ kind: "rules" }) },
      ],
    },
    {
      group: "Money",
      items: [
        { id: "problems", label: "Money owed", key: "m", icon: "money", go: () => ({ kind: "problems" }) },
        { id: "claims", label: "Claims", key: "c", icon: "claim", go: () => ({ kind: "claims", open: null }) },
      ],
    },
    {
      group: "Setup",
      items: [
        { id: "profiles", label: "Channel accounts", key: "a", icon: "accounts", go: () => ({ kind: "profiles" }) },
        { id: "guide", label: "Setup guides", key: "g", icon: "guide", go: () => ({ kind: "guide", channel: null, from: { kind: "home" } }) },
        // Backups and the app password are handled on the main computer only.
        ...(inWeb ? [] : ([
          { id: "backup", label: "Backup & restore", key: "b", icon: "backup", go: () => ({ kind: "backup" }) },
          { id: "password", label: "App password", key: "w", icon: "key", go: () => ({ kind: "password" }) },
        ] as NavItem[])),
        { id: "settings", label: "Settings", key: "s", icon: "gear", go: () => ({ kind: "settings" }) },
        { id: "lock", label: inWeb ? "Log out" : "Lock", key: "l", icon: "lock", go: () => (onlock(), null) },
      ],
    },
  ];
  const ALL = NAV.flatMap((g) => g.items);

  /** which nav item a view belongs to */
  function section(v: View): string {
    switch (v.kind) {
      case "order": return section(v.from);
      case "new-order": return "orders";
      case "edit": return "profiles";
      case "restore": return "backup";
      case "guide": return v.from.kind === "home" ? "guide" : "profiles";
      default: return v.kind;
    }
  }
  const active = $derived(section(view));

  function go(item: NavItem) {
    menuOpen = false;
    const v = item.go();
    if (!v) return;
    view = v;
    gen++;
  }

  // Phones and narrow windows: the sidebar becomes a drawer opened from the top bar.
  let menuOpen = $state(false);
  /** Sections always one tap away on a phone; the rest are under "Menu". */
  const BOTTOM = ["home", "orders", "pack", "inventory"];
  const activeLabel = $derived(ALL.find((i) => i.id === active)?.label ?? "");
  $effect(() => {
    if (!menuOpen) return;
    return pushKeys((e) => (e.key === "Escape" ? ((menuOpen = false), true) : false));
  });

  const home = () => ((view = { kind: "home" }), gen++);
  const openOrder = (id: string) => (view = { kind: "order", id, from: view.kind === "order" ? view.from : view });

  /** bumps to reload the notice bar */
  let noticeGen = $state(0);
  $effect(() => {
    void gen;
    void view;
    untrack(() => noticeGen++);
  });
  function fromNotice(screen: string) {
    if (screen === "channelStock") view = { kind: "channel-stock" };
    else if (screen === "update") view = { kind: "settings" };
    else view = { kind: "profiles" };
    gen++;
  }

  onMount(() => {
    // The once-a-day update check (skipped if switched off or already done today).
    checkForUpdate(false).then(() => noticeGen++, () => {});
  });

  // Automatic sync runs in the backend; show how it's doing, and refresh the notices
  // whenever a run finishes (new problems, or problems fixed).
  let sync = $state<AutoSyncStatus | null>(null);
  const syncText = $derived(syncLabel(sync));
  onMount(() => {
    let last = "";
    const poll = () =>
      autoSyncStatus().then(
        (s) => {
          sync = s;
          const key = `${s.last_ok_ago_secs !== null && s.last_ok_ago_secs < 10}|${s.problem}`;
          if (key !== last) (last = key), noticeGen++;
        },
        () => {},
      );
    void poll();
    const t = setInterval(poll, 10_000);
    return () => clearInterval(t);
  });
  const openSyncSettings = () => ((menuOpen = false), (view = { kind: "settings" }), gen++);

  onMount(() =>
    setFallback((e) => {
      if (e.key === "F2") return (finding = true), true;
      if (e.altKey && !e.ctrlKey && !e.metaKey) {
        const hit = ALL.find((i) => i.key === e.key.toLowerCase());
        if (hit) return go(hit), true;
      }
      return false;
    }),
  );
</script>

<div class="shell" class:menu-open={menuOpen}>
  <!-- Phones and narrow windows: a top bar (section name, find), a bottom bar with the most
       used sections, and "Menu" opening every section as a grid. The sidebar is for wide screens. -->
  <header class="topbar no-print">
    <span class="logo">e</span>
    <span class="title">{activeLabel}</span>
    <button class="tb-find" onclick={() => (finding = true)} aria-label="Find order"><Icon name="search" size={19} /></button>
  </header>
  <nav class="side no-print" aria-label="Main">
    <div class="brand"><span class="logo">e</span><span><b>ecombites</b> OMS</span><span class="beta" title="Beta: still being tested. Keep a backup and report problems in the WhatsApp community.">beta</span></div>
    {#if syncText}
      <button class="syncst" class:bad={!!sync?.problem} class:off={!!sync?.paused} onclick={openSyncSettings} title={sync?.problem ?? "Automatic sync: open Settings"}>
        <span class="dot"></span>{syncText}
      </button>
    {/if}
    <button class="find" onclick={() => ((menuOpen = false), (finding = true))}>
      <Icon name="search" size={16} /> Find order… <kbd>F2</kbd>
    </button>
    {#each NAV as g (g.group)}
      {#if g.group}<div class="group">{g.group}</div>{/if}
      {#each g.items as it (it.id)}
        <button class="nav" class:on={active === it.id} onclick={() => go(it)} aria-current={active === it.id ? "page" : undefined}>
          <Icon name={it.icon} />
          <span class="lbl">{it.label}</span>
          <kbd>Alt+{it.key.toUpperCase()}</kbd>
        </button>
      {/each}
    {/each}
    <div class="foot">
      {#if inWeb}
        <span>🔒 Connected to your main computer</span>
      {:else}
        <span title={status.secret_store ? `Keys in ${status.secret_store}` : ""}>🔒 Data stays on this computer</span>
      {/if}
      <span>Created by <button class="credit" onclick={() => openHelp("author.email")} title="exportnook@gmail.com">Rohit Singal</button></span>
      <span><button class="credit" onclick={() => openHelp("ecombites.site")} title="All ecombites apps, downloads and community">apps.ecombites.com</button></span>
    </div>
  </nav>

  {#if menuOpen}
    <div class="sheet no-print" role="dialog" aria-label="All sections">
      <div class="sheet-head">
        <span class="sheet-title">All sections</span>
        <button class="sheet-x" onclick={() => (menuOpen = false)} aria-label="Close menu"><Icon name="x" size={20} /></button>
      </div>
      {#each NAV as g (g.group)}
        {#if g.group}<div class="sheet-group">{g.group}</div>{/if}
        <div class="tiles">
          {#each g.items as it (it.id)}
            <button class="tile" class:on={active === it.id} onclick={() => go(it)}>
              <Icon name={it.icon} size={22} />
              <span>{it.label}</span>
            </button>
          {/each}
        </div>
      {/each}
      <p class="sheet-foot">
        {#if syncText}<button class="credit" onclick={openSyncSettings}>{syncText}</button> ·{/if}
        {inWeb ? "🔒 Connected to your main computer" : "🔒 Data stays on this computer"} ·
        <button class="credit" onclick={() => openHelp("ecombites.site")}>apps.ecombites.com</button>
      </p>
    </div>
  {/if}

  <nav class="bottombar no-print" aria-label="Main sections">
    {#each BOTTOM as id (id)}
      {@const it = ALL.find((i) => i.id === id)}
      {#if it}
        <button class:on={!menuOpen && active === it.id} onclick={() => go(it)}>
          <Icon name={it.icon} size={21} />
          <span>{it.id === "home" ? "Home" : it.id === "pack" ? "Pack" : it.label}</span>
        </button>
      {/if}
    {/each}
    <button class:on={menuOpen} onclick={() => (menuOpen = !menuOpen)} aria-expanded={menuOpen}>
      <Icon name="menu" size={21} />
      <span>Menu</span>
    </button>
  </nav>

  <main>
    <NoticeBar refresh={noticeGen} ongo={fromNotice} />
    {#key gen}
      {#if view.kind === "home"}
        <Dashboard
          ongo={(k) => {
            if (k === "orders-late") view = { kind: "orders", stage: "late" };
            else if (k.startsWith("orders:")) view = { kind: "orders", stage: k.slice(7) as Stage };
            else {
              const it = ALL.find((i) => i.id === k);
              if (it) go(it);
            }
          }}
        />
      {:else if view.kind === "orders"}
        <Orders stage={view.stage} onopen={openOrder} onnew={() => (view = { kind: "new-order" })} onpack={() => (view = { kind: "pack" })} onback={home} />
      {:else if view.kind === "order"}
        {@const from = view.from}
        <OrderDetail
          id={view.id}
          onback={() => (view = from)}
          onreturn={(orderId) => (view = { kind: "returns", orderId, returnId: null })}
        />
      {:else if view.kind === "new-order"}
        <NewOrder onback={() => (view = { kind: "orders", stage: null })} ondone={(id) => (view = { kind: "order", id, from: { kind: "orders", stage: "new" } })} />
      {:else if view.kind === "pack"}
        <PackStation onback={home} onopen={openOrder} />
      {:else if view.kind === "picklists"}
        <Picklists onback={home} />
      {:else if view.kind === "returns"}
        <Returns orderId={view.orderId} returnId={view.returnId} onback={home} onorder={openOrder} />
      {:else if view.kind === "inventory"}
        <Inventory onback={home} />
      {:else if view.kind === "purchases"}
        <Purchases onback={home} />
      {:else if view.kind === "channel-stock"}
        <ChannelStock onback={home} />
      {:else if view.kind === "profiles"}
        <Profiles onback={home} onedit={(id) => (view = { kind: "edit", id })} />
      {:else if view.kind === "edit"}
        <ProfileEdit
          id={view.id}
          onback={() => (view = { kind: "profiles" })}
          onguide={(channel, id) => (view = { kind: "guide", channel, from: { kind: "edit", id } })}
        />
      {:else if view.kind === "guide"}
        {@const from = view.from}
        <SetupGuide
          channelId={view.channel}
          onback={() => (from.kind === "home" ? home() : (view = from))}
          onaccounts={() => (view = from.kind === "edit" ? from : { kind: "profiles" })}
        />
      {:else if view.kind === "catalog"}
        <Catalog onback={home} />
      {:else if view.kind === "rules"}
        <FeeRules onback={home} />
      {:else if view.kind === "problems"}
        <Problems onback={home} onclaim={(id) => (view = { kind: "claims", open: id })} />
      {:else if view.kind === "claims"}
        <Claims openId={view.open} onback={home} />
      {:else if view.kind === "backup"}
        <Backup onback={home} onrestore={() => (view = { kind: "restore" })} />
      {:else if view.kind === "restore"}
        <Restore replacing={true} onback={() => (view = { kind: "backup" })} ondone={(s) => (home(), onstatus(s))} />
      {:else if view.kind === "password"}
        <ChangePassword onback={home} />
      {:else if view.kind === "settings"}
        <Settings onback={home} onchanged={() => noticeGen++} />
      {/if}
    {/key}
  </main>
</div>

{#if finding}
  <QuickFind
    onclose={() => (finding = false)}
    onorder={(id) => ((finding = false), openOrder(id))}
    onreturn={(id) => ((finding = false), (view = { kind: "returns", orderId: null, returnId: id }))}
  />
{/if}

<style>
  .shell { display: grid; grid-template-columns: 220px 1fr; height: 100%; }
  .side {
    background: var(--side-bg); color: var(--side-fg); display: flex; flex-direction: column; gap: 1px;
    padding: 0.9rem 0.6rem; overflow-y: auto;
  }
  .brand { display: flex; align-items: center; gap: 0.45rem; padding: 0 0.5rem 0.7rem; font-size: 1.05rem; color: #fff; white-space: nowrap; }
  .brand b { color: #93c5fd; font-weight: 700; }
  .syncst { display: flex; align-items: center; gap: 0.45rem; width: auto; margin: -0.3rem 0.5rem 0.6rem; padding: 0; background: none; border: 0; color: #94a3b8; font-size: 0.78rem; cursor: pointer; text-align: left; }
  .syncst:hover { color: #e2e8f0; }
  .syncst .dot { width: 0.5rem; height: 0.5rem; border-radius: 50%; background: #22c55e; flex: none; }
  .syncst.bad .dot { background: #ef4444; }
  .syncst.off .dot { background: #94a3b8; }
  .beta { font-size: 0.58rem; font-weight: 700; text-transform: uppercase; letter-spacing: 0.04em; padding: 0.08rem 0.3rem; border-radius: 5px; background: #f59e0b; color: #1f2937; }
  .logo {
    width: 1.8rem; height: 1.8rem; border-radius: 8px; background: linear-gradient(135deg, #3b82f6, #14b8a6);
    display: grid; place-items: center; font-weight: 800; color: #fff;
  }
  .find {
    display: flex; align-items: center; gap: 0.5rem; color: var(--side-muted); font-size: 0.85rem; padding: 0.45rem 0.6rem;
    border: 1px solid #334155; border-radius: 8px; margin-bottom: 0.4rem; background: rgb(255 255 255 / 0.03); white-space: nowrap;
  }
  .find kbd { margin-left: auto; background: transparent; color: var(--side-muted); border-color: #475569; }
  .group { font-size: 0.7rem; text-transform: uppercase; letter-spacing: 0.08em; color: var(--side-muted); padding: 0.7rem 0.6rem 0.2rem; font-weight: 600; }
  .nav {
    display: flex; align-items: center; gap: 0.6rem; padding: 0.34rem 0.6rem; color: var(--side-fg); font-size: 0.88rem; white-space: nowrap;
    border-radius: 7px;
  }
  .nav:hover { background: rgb(255 255 255 / 0.05); }
  .nav.on { background: var(--side-active); color: #fff; box-shadow: inset 3px 0 0 #60a5fa; }
  .nav .lbl { flex: 1; }
  .nav kbd { margin: 0; background: transparent; border-color: transparent; color: var(--side-muted); font-weight: 500; font-size: 0.68rem; display: none; }
  .nav:hover kbd { display: inline; }
  .nav:hover .lbl { overflow: hidden; text-overflow: ellipsis; }
  .foot { margin-top: auto; padding: 0.8rem 0.6rem 0; display: grid; gap: 0.2rem; font-size: 0.72rem; color: var(--side-muted); }
  .credit { width: auto; color: var(--side-fg); background: none; border: 0; padding: 0; font: inherit; text-decoration: underline; cursor: pointer; }
  main { padding: 1.4rem 1.8rem 2rem; overflow: auto; min-width: 0; }
  .topbar { display: none; }
  @media (max-width: 1100px) {
    .shell { grid-template-columns: 200px 1fr; }
    main { padding: 1.1rem 1.2rem; }
  }
  .bottombar, .sheet { display: none; }
  /* Phones and narrow windows: top bar, bottom bar, and a grid of all sections. */
  @media (max-width: 820px) {
    .shell { display: block; height: auto; min-height: 100%; }
    .side { display: none; }
    .topbar {
      display: flex; align-items: center; gap: 0.6rem; position: sticky; top: 0; z-index: 40;
      height: 3.1rem; padding: 0 0.5rem 0 0.8rem; background: var(--side-bg); color: #fff;
      box-shadow: 0 1px 6px rgb(0 0 0 / 0.25);
    }
    .topbar .logo { width: 1.6rem; height: 1.6rem; font-size: 0.9rem; flex: none; }
    .topbar .title { flex: 1; font-weight: 600; font-size: 1rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .tb-find { width: 2.6rem; height: 2.6rem; padding: 0; display: grid; place-items: center; color: #fff; border-radius: 8px; flex: none; }

    .bottombar {
      display: grid; grid-template-columns: repeat(5, 1fr); position: fixed; left: 0; right: 0; bottom: 0; z-index: 45;
      background: var(--panel); border-top: 1px solid var(--line); box-shadow: 0 -2px 10px rgb(0 0 0 / 0.08);
      padding-bottom: env(safe-area-inset-bottom);
    }
    .bottombar button {
      width: auto; display: grid; justify-items: center; gap: 0.15rem; padding: 0.45rem 0.2rem 0.4rem;
      font-size: 0.68rem; font-weight: 600; color: var(--muted); border-radius: 0; text-align: center;
    }
    .bottombar button span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
    .bottombar button.on { color: var(--accent); box-shadow: inset 0 2px 0 var(--accent); }

    .sheet {
      display: block; position: fixed; left: 0; right: 0; top: 3.1rem; bottom: calc(3.4rem + env(safe-area-inset-bottom));
      z-index: 44; background: var(--bg); overflow-y: auto; padding: 0.4rem 0.8rem 1rem;
    }
    .sheet-head { display: flex; align-items: center; justify-content: space-between; padding: 0.3rem 0 0.2rem; }
    .sheet-title { font-weight: 700; font-size: 1.05rem; }
    .sheet-x { width: 2.4rem; height: 2.4rem; padding: 0; display: grid; place-items: center; color: var(--muted); }
    .sheet-group { font-size: 0.7rem; text-transform: uppercase; letter-spacing: 0.08em; color: var(--muted); font-weight: 700; margin: 0.7rem 0 0.35rem; }
    .tiles { display: grid; grid-template-columns: repeat(3, 1fr); gap: 0.45rem; }
    .tile {
      width: auto; display: grid; justify-items: center; align-content: center; gap: 0.3rem; min-height: 4.4rem; padding: 0.5rem 0.3rem;
      background: var(--panel); border: 1px solid var(--line); border-radius: 10px; text-align: center;
      font-size: 0.78rem; font-weight: 600; color: var(--fg); line-height: 1.2;
    }
    .tile :global(svg) { color: var(--accent); }
    .tile.on { border-color: var(--accent); background: var(--accent-soft); }
    .sheet-foot { margin: 1rem 0 0; font-size: 0.75rem; color: var(--muted); text-align: center; }
    .sheet-foot .credit { color: var(--accent); }

    main { padding: 0.9rem 0.8rem calc(4.6rem + env(safe-area-inset-bottom)); overflow: visible; }
  }
</style>
