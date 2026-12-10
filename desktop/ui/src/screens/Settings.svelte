<script lang="ts">
  // App settings: automatic sync, updates (daily check + update inside the app), two-step
  // login, access from anywhere, about.
  import { onMount, tick } from "svelte";
  import {
    autostart,
    autoSyncStatus,
    pauseAutoSync,
    setAutoSync,
    setAutostart,
    syncLabel,
    type AutoSyncStatus,
    type SyncEvery,
    appVersion,
    beginTwoFactor,
    checkForUpdate,
    confirmTwoFactor,
    disableTwoFactor,
    findUpdate,
    inWeb,
    installUpdate,
    onUpdateProgress,
    openHelp,
    setUpdateCheck,
    setWebAccess,
    twoFactorStatus,
    updateSettings,
    webAccess,
    type AvailableUpdate,
    type WebAccessInfo,
    type TwoFactorSetup,
    type TwoFactorStatus,
    type UpdateSettings,
  } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";
  import { when } from "../lib/format";
  import Toggle from "../lib/Toggle.svelte";

  let { onback, onchanged }: { onback: () => void; onchanged: () => void } = $props();

  let version = $state("");
  let s = $state<UpdateSettings | null>(null);
  let on = $state(true);
  let note = $state("");
  let error = $state("");
  let busy = $state(false);

  // Update inside the app
  let available = $state<AvailableUpdate | null>(null);
  let installing = $state(false);
  let progress = $state<{ done: number; total: number | null } | null>(null);

  // Two-step login: off → setup (QR + first code) → codes (recovery codes shown once) → on.
  let tf = $state<TwoFactorStatus | null>(null);
  let tfOn = $state(false);
  let mode = $state<"" | "setup" | "codes" | "disable">("");
  let setup = $state<TwoFactorSetup | null>(null);
  let code = $state("");
  let recovery = $state<string[]>([]);
  let codeEl: HTMLInputElement | undefined = $state();

  // Access from anywhere (desktop only): the switch, and the live state while it is on.
  let wa = $state<WebAccessInfo | null>(null);
  let waOn = $state(false);
  let waBusy = $state(false);
  let copied = $state(false);

  // Automatic sync: how often, peak season, pause; start with the computer (desktop only).
  let as = $state<AutoSyncStatus | null>(null);
  let every = $state<SyncEvery>("auto");
  let peak = $state(false);
  let boot = $state<boolean | null>(null);
  let bootOn = $state(false);
  const EVERY: [SyncEvery, string][] = [
    ["auto", "Auto: faster when orders come in (recommended)"],
    ["min2", "Every 2 minutes"],
    ["min5", "Every 5 minutes"],
    ["min15", "Every 15 minutes"],
    ["min30", "Every 30 minutes"],
  ];
  const loadAs = () => autoSyncStatus().then((x) => (as = x), () => {});
  onMount(() => {
    autoSyncStatus().then((x) => ((as = x), (every = x.settings.every), (peak = x.settings.peak)), (e) => (error = String(e)));
    if (!inWeb) autostart().then((x) => ((boot = x), (bootOn = x)), () => {});
    const t = setInterval(loadAs, 5000);
    return () => clearInterval(t);
  });
  $effect(() => {
    if (!as || (every === as.settings.every && peak === as.settings.peak)) return;
    setAutoSync({ every, peak }).then(
      (x) => ((as = x), (note = peak ? "Peak season: checking for orders every minute." : "Sync timing saved.")),
      (e) => (error = String(e)),
    );
  });
  $effect(() => {
    if (boot === null || bootOn === boot) return;
    setAutostart(bootOn).then(
      (x) => ((boot = x), (bootOn = x), (note = x ? "ecombites OMS will start with the computer." : "ecombites OMS won't start with the computer.")),
      (e) => ((error = String(e)), (bootOn = boot ?? false)),
    );
  });
  async function togglePause() {
    if (!as) return;
    as = await pauseAutoSync(!as.paused).catch((e) => ((error = String(e)), as));
  }
  function nextText(s: AutoSyncStatus): string {
    if (s.paused || s.next_in_secs === null) return "";
    const t = s.next_in_secs;
    return t < 60 ? "Next check in under a minute." : `Next check in ${Math.round(t / 60)} min.`;
  }

  function loadWa() {
    webAccess().then((x) => ((wa = x), waBusy || (waOn = x.on)), () => {});
  }

  // While it is on, keep the address and the number of browsers fresh.
  $effect(() => {
    if (inWeb || !wa?.on) return;
    const t = setInterval(loadWa, wa.state === "starting" ? 1500 : 5000);
    return () => clearInterval(t);
  });

  $effect(() => {
    if (!wa || waBusy || waOn === wa.on) return;
    waBusy = true;
    error = "";
    setWebAccess(waOn)
      .then((x) => ((wa = x), (note = waOn ? "Starting access from anywhere…" : "Access from anywhere is off. Browsers were logged out.")))
      .catch((e) => ((error = String(e)), (waOn = wa?.on ?? false)))
      .finally(() => (waBusy = false));
  });

  async function copyUrl() {
    if (!wa?.url) return;
    await navigator.clipboard.writeText(wa.url).catch(() => {});
    copied = true;
    setTimeout(() => (copied = false), 2000);
  }

  onMount(() => {
    if (inWeb) {
      appVersion().then((v) => (version = v), () => {});
      return pushKeys((e) => (e.key === "Escape" ? (onback(), true) : false));
    }
    loadWa();
    appVersion().then((v) => (version = v), () => {});
    updateSettings().then((x) => ((s = x), (on = x.enabled)), (e) => (error = String(e)));
    twoFactorStatus().then((x) => ((tf = x), (tfOn = x.enabled)), (e) => (error = String(e)));
    findUpdate().then((u) => (available = u), () => {});
    let unlisten: (() => void) | undefined;
    onUpdateProgress((p) => (progress = p)).then((u) => (unlisten = u));
    const off = pushKeys((e) => {
      if (installing) return true;
      if (e.key === "Escape") {
        if (mode === "setup" || mode === "disable") return cancelTf(), true;
        if (mode === "codes") return true; // must press "I've saved them"
        return onback(), true;
      }
      if (e.key === "Enter" && e.target === codeEl) return void submitCode(), true;
      if (e.target instanceof HTMLInputElement) return false;
      if (e.ctrlKey || e.altKey || e.metaKey) return false;
      const k = e.key.toLowerCase();
      if (k === "c") return void checkNow(), true;
      if (k === "u" && available) return void update(), true;
      return false;
    });
    return () => (off(), unlisten?.());
  });

  // Save as soon as the switch moves.
  $effect(() => {
    if (!s || on === s.enabled) return;
    setUpdateCheck(on).then((x) => ((s = x), (note = on ? "Update check on." : "Update check off. Nothing is sent."), onchanged()), (e) => (error = String(e)));
  });

  // The two-step switch starts the matching flow; it only stays moved once the flow finishes.
  $effect(() => {
    if (!tf || mode || tfOn === tf.enabled) return;
    if (tfOn) void startSetup();
    else void startDisable();
  });

  async function checkNow() {
    if (busy || !on) return;
    busy = true;
    note = "Checking…";
    error = "";
    try {
      s = await checkForUpdate(true);
      available = await findUpdate().catch(() => null);
      note = s.latest && s.latest !== version ? `Version ${s.latest} is available.` : "You have the latest version.";
      onchanged();
    } catch (e) {
      note = "";
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function update() {
    if (installing) return;
    installing = true;
    error = "";
    note = "Downloading the update…";
    try {
      await installUpdate(); // the app restarts when done
    } catch (e) {
      installing = false;
      progress = null;
      note = "";
      error = String(e);
    }
  }

  function pct(p: { done: number; total: number | null }): string {
    if (!p.total) return `${(p.done / 1048576).toFixed(1)} MB`;
    return `${Math.min(100, Math.round((p.done / p.total) * 100))}%`;
  }

  async function focusCode() {
    await tick();
    codeEl?.focus();
  }

  async function startSetup() {
    error = "";
    note = "";
    try {
      setup = await beginTwoFactor();
      mode = "setup";
      code = "";
      void focusCode();
    } catch (e) {
      tfOn = false;
      error = String(e);
    }
  }

  function startDisable() {
    error = "";
    note = "";
    mode = "disable";
    code = "";
    void focusCode();
  }

  function cancelTf() {
    mode = "";
    setup = null;
    code = "";
    tfOn = tf?.enabled ?? false;
  }

  async function submitCode() {
    if (!code.trim()) return;
    error = "";
    try {
      if (mode === "setup") {
        recovery = await confirmTwoFactor(code.trim());
        setup = null;
        mode = "codes";
      } else if (mode === "disable") {
        tf = await disableTwoFactor(code.trim());
        tfOn = false;
        mode = "";
        note = "Two-step login is off.";
      }
      code = "";
    } catch (e) {
      error = String(e);
      code = "";
      void focusCode();
    }
  }

  async function savedCodes() {
    recovery = [];
    tf = await twoFactorStatus();
    tfOn = tf.enabled;
    mode = "";
    note = "Two-step login is on. You'll be asked for a code after your password.";
  }

  function qrSrc(svg: string): string {
    return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
  }
</script>

<div class="page-head">
  <div>
    <h2>Settings</h2>
    <p>ecombites OMS {version ? `version ${version}` : ""} · beta: still being tested, so keep a backup.</p>
  </div>
</div>

<section class="card">
  <h3>Automatic sync</h3>
  {#if as && as.accounts === 0}
    <p class="small muted">No channel account syncs by itself yet. WooCommerce accounts with “bring in orders” or “send stock” switched on sync automatically while the app is unlocked.</p>
  {:else if as}
    <p class="small" class:error={!!as.problem}>
      {syncLabel(as)} · {as.accounts} account{as.accounts === 1 ? "" : "s"}. {nextText(as)}
      {#if as.problem}<br />{as.problem}{/if}
    </p>
  {/if}
  <label>
    Check for new orders
    <select bind:value={every} disabled={!as || peak}>
      {#each EVERY as [v, l] (v)}<option value={v}>{l}</option>{/each}
    </select>
  </label>
  <Toggle bind:checked={peak} disabled={!as} label="Peak season" hint="Check every minute all day (sales, festivals). Changed stock is always sent within about half a minute." />
  {#if !inWeb && boot !== null}
    <Toggle bind:checked={bootOn} label="Start with the computer" hint="The app opens locked; sync starts after you type your password. Closing the window keeps it syncing from the tray." />
  {/if}
  <button class="btn" onclick={togglePause} disabled={!as || as.accounts === 0}>{as?.paused ? "Resume sync" : "Pause sync"}</button>
</section>

{#if inWeb}
<section class="card">
  <p class="muted" style="margin:0">Updates, two-step login, start-up and access from anywhere are set on the main computer.</p>
</section>
{:else}
<section class="card">
  <h3>Updates</h3>
  <Toggle bind:checked={on} label="Check for new versions once a day" hint="This also lets ecombites count how many copies are in use. Only a random id, the version and your operating system are sent." />
  <p class="small muted" style="margin-top:0.7rem">
    {#if s?.checked_at}Last checked {when(s.checked_at)}.{/if}
    {#if s?.latest}Latest: {s.latest}.{/if}
  </p>
  {#if available}
    <div class="update">
      <div>
        <strong>Version {available.version} is ready to install</strong>
        {#if available.notes}<p class="small muted notes">{available.notes}</p>{/if}
        {#if installing}
          <p class="small" aria-live="polite">{progress ? `Downloading… ${pct(progress)}` : "Starting…"} The app will lock and restart by itself.</p>
        {/if}
      </div>
      <button class="btn primary" onclick={update} disabled={installing}>Update now <kbd>U</kbd></button>
    </div>
  {/if}
  <button class="btn" onclick={checkNow} disabled={busy || !on || installing}>Check now <kbd>C</kbd></button>
  <button class="btn" onclick={() => openHelp("ecombites.versions")}>All versions</button>
</section>

<section class="card">
  <h3>Two-step login</h3>
  <Toggle
    bind:checked={tfOn}
    disabled={!tf || mode === "codes"}
    label="Ask for a code from my phone after the password"
    hint={tf?.enabled ? `On. ${tf.recovery_left} recovery code${tf.recovery_left === 1 ? "" : "s"} left.` : "Off. Uses Google Authenticator, Microsoft Authenticator or a similar app."}
  />

  {#if mode === "setup" && setup}
    <div class="setup">
      <img src={qrSrc(setup.qr_svg)} alt="QR code for your authenticator app" width="180" height="180" />
      <div>
        <ol class="small">
          <li>Open your authenticator app and add an account.</li>
          <li>Scan this QR code, or type the key: <code class="key">{setup.secret}</code></li>
          <li>Type the 6-digit code it shows.</li>
        </ol>
        <label>
          Code
          <input bind:this={codeEl} bind:value={code} inputmode="numeric" autocomplete="one-time-code" maxlength="7" class="code" />
        </label>
        <button class="btn primary" onclick={submitCode}>Switch on <kbd>Enter</kbd></button>
        <button class="btn" onclick={cancelTf}>Cancel <kbd>Esc</kbd></button>
      </div>
    </div>
  {:else if mode === "codes"}
    <div class="codes">
      <p><strong>Save these recovery codes now.</strong> Each one opens the app once if your phone is lost. They won't be shown again.</p>
      <ul>{#each recovery as c (c)}<li><code>{c}</code></li>{/each}</ul>
      <button class="btn primary" onclick={savedCodes}>I've saved them</button>
    </div>
  {:else if mode === "disable"}
    <div class="setup-off">
      <label>
        Code from your authenticator app (or a recovery code) to switch off
        <input bind:this={codeEl} bind:value={code} autocomplete="one-time-code" maxlength="12" class="code" />
      </label>
      <button class="btn danger" onclick={submitCode}>Switch off <kbd>Enter</kbd></button>
      <button class="btn" onclick={cancelTf}>Cancel <kbd>Esc</kbd></button>
    </div>
  {/if}
</section>

<section class="card">
  <h3>Access from anywhere</h3>
  <Toggle
    bind:checked={waOn}
    disabled={!wa || waBusy || (!waOn && (!tf?.enabled || !wa.available))}
    label="Open this app from a phone or another computer, in a web browser"
    hint={!wa?.available
      ? "Not included in this copy of the app."
      : !tf?.enabled && !waOn
        ? "Switch on two-step login first: browser logins always ask for the password and a code."
        : "Works while this computer is on and the app is open. Your data travels encrypted through Cloudflare's network."}
  />
  {#if wa?.on}
    {#if wa.state === "starting"}
      <p class="small muted" aria-live="polite">Connecting to Cloudflare…</p>
    {:else if wa.state === "failed"}
      <p class="error small" role="alert">{wa.message}</p>
    {:else if wa.url}
      <div class="setup">
        {#if wa.qr_svg}<img src={qrSrc(wa.qr_svg)} alt="QR code of the web address" width="160" height="160" />{/if}
        <div>
          <p class="small" style="margin-top:0">Open this address on your phone or another computer, then log in with your app password and a code:</p>
          <p><code class="key url">{wa.url}</code></p>
          <button class="btn" onclick={copyUrl}>{copied ? "Copied" : "Copy address"}</button>
          <p class="small muted">The address changes every time the app starts. {wa.browsers ? `${wa.browsers} browser${wa.browsers === 1 ? "" : "s"} logged in now.` : "No browser logged in now."}</p>
          <p class="small muted">Locking the app here logs every browser out.</p>
        </div>
      </div>
    {/if}
  {/if}
</section>
{/if}

<section class="card">
  <h3>About</h3>
  <p class="muted">Free software, created by Rohit Singal.
    <button class="link" onclick={() => openHelp("author.email")}>exportnook@gmail.com</button>
  </p>
  <p class="muted">All ecombites apps, downloads and the seller community:
    <button class="link" onclick={() => openHelp("ecombites.site")}>apps.ecombites.com</button>
  </p>
  <p class="muted">Questions, ideas, problems:
    <button class="link" onclick={() => openHelp("community.whatsapp")}>join the seller community on WhatsApp</button>
  </p>
</section>

{#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint">
  {#if available && !inWeb}<span><kbd>U</kbd> Update now</span>{/if}
  {#if !inWeb}<span><kbd>C</kbd> Check now</span>{/if}<span><kbd>Esc</kbd> Back</span>
</p>

<style>
  .update { display: flex; justify-content: space-between; align-items: center; gap: 1rem; padding: 0.8rem 1rem; margin-bottom: 0.8rem; border: 1px solid var(--accent); border-radius: 8px; background: var(--accent-soft); }
  .update .notes { white-space: pre-line; margin: 0.2rem 0 0; }
  .update p { margin: 0.3rem 0 0; }
  .setup { display: flex; gap: 1.4rem; align-items: flex-start; margin-top: 1rem; flex-wrap: wrap; }
  .setup img { border: 1px solid var(--line); border-radius: 8px; background: #fff; }
  .setup ol { margin: 0 0 0.8rem; padding-left: 1.2rem; line-height: 1.7; }
  .key { font-size: 0.9rem; user-select: all; }
  .url { font-size: 1rem; word-break: break-all; }
  .code { font-size: 1.2rem; letter-spacing: 0.25em; max-width: 11rem; }
  .codes { margin-top: 1rem; }
  .codes ul { list-style: none; padding: 0; display: grid; grid-template-columns: repeat(4, max-content); gap: 0.4rem 1.4rem; margin: 0.6rem 0 1rem; }
  .codes code { font-size: 1rem; user-select: all; }
  .setup-off { margin-top: 1rem; }
</style>
