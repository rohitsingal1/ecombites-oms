<script lang="ts">
  import { onMount } from "svelte";
  import { appInfo, COMMUNITY_URL, hideWindow, inWeb, lock, LOGGED_OUT, onCloseRequested, openHelp, quitApp, SITE_URL, status, webMe, type AppInfo, type Status } from "./lib/ipc";
  import { dispatchKey, pushKeys } from "./lib/keys";
  import SetPassword from "./screens/SetPassword.svelte";
  import Unlock from "./screens/Unlock.svelte";
  import Home from "./screens/Home.svelte";
  import Restore from "./screens/backup/Restore.svelte";
  import WebLogin from "./screens/WebLogin.svelte";

  let info = $state<AppInfo | null>(null);
  let st = $state<Status | null>(null);
  let error = $state("");
  let quitting = $state(false);
  // Closing hides the window to the tray and sync keeps running (desktop, unlocked).
  // After the seller chose "Hide" once, the close button hides without asking.
  const HIDE_KEY = "ecombites.closeHides";
  let noTray = $state(false);
  const canHide = $derived(!inWeb && !!st?.unlocked && !noTray);
  let restoring = $state(false);

  // In a browser (Access from anywhere): logged in or not, and why the login ended.
  let webIn = $state(false);
  let webMsg = $state("");

  async function afterWebLogin() {
    webIn = true;
    webMsg = "";
    appInfo().then((i) => (info = i), () => {});
    st = await status().catch((e) => ((error = String(e)), null));
  }

  function webLoggedOut(msg = "") {
    webIn = false;
    st = null;
    quitting = false;
    webMsg = msg;
  }

  onMount(() => {
    if (inWeb) {
      const onOut = (e: Event) => webLoggedOut(String((e as CustomEvent).detail ?? ""));
      window.addEventListener(LOGGED_OUT, onOut);
      webMe()
        .then((me) => {
          info = { name: "ecombites OMS", version: me.version };
          if (me.logged_in) void afterWebLogin();
        })
        .catch((e) => (error = String(e)));
      return () => window.removeEventListener(LOGGED_OUT, onOut);
    }
    appInfo().then((i) => (info = i));
    status().then((s) => (st = s)).catch((e) => (error = String(e)));
    // The window's close button asks the same question as Esc at the root screen.
    let unlisten: (() => void) | undefined;
    onCloseRequested(() => void onClose()).then((u) => (unlisten = u));
    return () => unlisten?.();
  });

  // The quit prompt is the topmost key handler while it is showing.
  $effect(() => {
    if (!quitting) return;
    return pushKeys((e) => {
      const k = e.key.toLowerCase();
      if (k === "enter" || k === "y") void doQuit();
      else if (k === "h" && canHide) void doHide();
      else if (k === "escape" || k === "n") quitting = false;
      return true;
    });
  });

  function onKey(e: KeyboardEvent) {
    if (dispatchKey(e)) return;
    // Esc not consumed by any screen means we are at the root: ask before quitting.
    if (e.key === "Escape") quitting = true;
  }

  async function doLock() {
    await lock();
    if (inWeb) return webLoggedOut("You have logged out.");
    st = await status();
  }

  async function onClose() {
    if (canHide && localStorage.getItem(HIDE_KEY) === "yes" && (await hideWindow())) return;
    quitting = true;
  }

  async function doHide() {
    if (await hideWindow()) {
      localStorage.setItem(HIDE_KEY, "yes");
      quitting = false;
    } else noTray = true; // no tray on this desktop: hiding would lose the window
  }

  async function doQuit() {
    await quitApp();
    if (inWeb) webLoggedOut("You have logged out.");
  }
</script>

<svelte:window onkeydown={onKey} />

{#if st?.unlocked && !error && (!inWeb || webIn)}
  <Home status={st} onlock={doLock} onstatus={(s) => (st = s)} />
{:else}
  <div class="auth">
    <div class="panel">
      <header>
        <span class="logo">e</span>
        <h1><span class="brand">ecombites</span> OMS</h1>
        <span class="beta">beta</span>
        {#if info}<span class="ver">v{info.version}</span>{/if}
      </header>
      {#if error}
        <p class="error" role="alert">{error}</p>
      {:else if inWeb}
        <WebLogin ondone={afterWebLogin} message={webMsg} />
      {:else if !st}
        <p class="muted">Loading…</p>
      {:else if restoring}
        <Restore replacing={st.set_up} onback={() => (restoring = false)} ondone={(s) => ((st = s), (restoring = false))} />
      {:else if !st.set_up}
        <SetPassword ondone={(s) => (st = s)} onrestore={() => (restoring = true)} />
      {:else}
        {#key st.needs_code}<Unlock needsCode={st.needs_code} ondone={(s) => (st = s)} onrestore={() => (restoring = true)} />{/key}
      {/if}
    </div>
    <p class="tag">Orders, stock, returns and channel payments for Indian sellers. Your data stays on this computer; the app only talks to your sales channels, with your own keys (and, only if you switch on Access from anywhere, to your own browsers through Cloudflare).
    </p>
    <p class="links">
      {#if inWeb}
        <a href={COMMUNITY_URL} target="_blank" rel="noopener">Join the seller community on WhatsApp</a>
        <span>·</span>
        <a href={SITE_URL} target="_blank" rel="noopener">apps.ecombites.com</a>
      {:else}
        <button class="site" onclick={() => openHelp("community.whatsapp")}>Join the seller community on WhatsApp</button>
        <span>·</span>
        <button class="site" onclick={() => openHelp("ecombites.site")}>apps.ecombites.com</button>
      {/if}
    </p>
  </div>
{/if}

{#if quitting}
  <div class="scrim">
    <div class="dialog" role="alertdialog" aria-label={inWeb ? "Log out?" : "Quit ecombites OMS?"}>
      <h2>{inWeb ? "Log out?" : "Quit ecombites OMS?"}</h2>
      {#if canHide}
        <p class="muted">Hide it instead to keep syncing orders and stock in the background. Open it again from the ecombites icon near the clock, or by starting the app again.</p>
      {:else}
        <p class="muted">{inWeb ? "The app keeps running on your main computer." : "The app will lock and stop syncing. You'll need your app password next time."}</p>
      {/if}
      {#if noTray}<p class="muted">This desktop has no tray icon area, so the app can't keep running hidden.</p>{/if}
      <div class="row">
        {#if canHide}<button class="active" onclick={() => doHide()}><kbd>H</kbd> Hide, keep syncing</button>{/if}
        <button class:active={!canHide} onclick={() => doQuit()}><kbd>Y</kbd> {inWeb ? "Log out" : "Quit"}</button>
        <button onclick={() => (quitting = false)}><kbd>N</kbd> Stay</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .auth { min-height: 100%; display: grid; place-content: center; gap: 1rem; padding: 2rem; background:
      radial-gradient(1200px 500px at 20% -10%, color-mix(in srgb, var(--accent) 14%, transparent), transparent),
      var(--bg); }
  .panel { width: min(34rem, 92vw); background: var(--panel); border: 1px solid var(--line); border-radius: 14px; box-shadow: var(--shadow-lg); padding: 1.6rem 1.8rem; }
  .panel :global(input), .panel :global(label) { max-width: none; }
  header { display: flex; align-items: center; gap: 0.6rem; margin-bottom: 1.1rem; }
  h1 { margin: 0; font-size: 1.35rem; }
  .brand { color: var(--accent); }
  .beta { font-size: 0.65rem; font-weight: 700; text-transform: uppercase; letter-spacing: 0.06em; padding: 0.12rem 0.4rem; border-radius: 5px; background: #f59e0b; color: #1f2937; }
  .ver { margin-left: auto; color: var(--muted); font-size: 0.8rem; }
  .logo { width: 2rem; height: 2rem; border-radius: 9px; background: linear-gradient(135deg, #3b82f6, #14b8a6); display: grid; place-items: center; font-weight: 800; color: #fff; }
  .tag { width: min(34rem, 92vw); color: var(--muted); font-size: 0.85rem; text-align: center; margin: 0; }
  .links { width: min(34rem, 92vw); margin: -0.4rem 0 0; display: flex; flex-wrap: wrap; justify-content: center; gap: 0.3rem 0.5rem; font-size: 0.85rem; color: var(--muted); }
  .links a, .site { width: auto; flex: none; background: none; border: 0; padding: 0; font: inherit; color: var(--accent, inherit); text-decoration: underline; cursor: pointer; }
  .scrim { position: fixed; inset: 0; display: grid; place-items: center; background: rgb(0 0 0 / 0.45); z-index: 50; }
  .dialog { background: var(--panel); border: 1px solid var(--line); border-radius: 12px; padding: 1.2rem 1.6rem; min-width: 20rem; box-shadow: var(--shadow-lg); }
  .dialog h2 { margin: 0 0 0.3rem; font-size: 1.2rem; }
  .row { display: flex; flex-wrap: wrap; gap: 0.6rem; margin-top: 1rem; }
</style>
