<script lang="ts">
  import "../app.css";
  import { onMount, type Snippet } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { agent } from "$lib/agent.svelte";
  import { device, initDevice } from "$lib/device.svelte";
  import Battery from "$lib/components/Battery.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import UpdateNotice from "$lib/components/UpdateNotice.svelte";
  import { notifications } from "$lib/notifications.svelte";
  import { updates } from "$lib/updates.svelte";


  let { children }: { children: Snippet } = $props();

  const tabs = [
    { href: "/", icon: "home", label: "Home" },
    { href: "/downloads", icon: "download", label: "Downloads" },
    { href: "/view", icon: "cast", label: "Mirroring" },
    { href: "/system", icon: "performance", label: "System" },
    { href: "/settings", icon: "settings", label: "Settings" },
  ];

  const battery = $derived(agent.state?.steam.topics.battery);
  // Old data stays visible while reconnecting, dimmed and with its age in the top bar.
  const stale = $derived(!!agent.state && !agent.live);
  const lastUpdate = $derived(
    new Date(agent.receivedAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }),
  );

  // The bell: notification sharing is opt-in and easy to switch off again (someone else wearing
  // the headset). Switching it on without notification access leads to Android's access page
  // (and to Settings, which explains the "restricted settings" step for sideloaded apps).
  function toggleNotifications() {
    if (notifications.enabled) {
      notifications.setEnabled(false);
      return;
    }
    notifications.setEnabled(true);
    if (!notifications.access) {
      goto("/settings");
      notifications.openAccessSettings();
    }
  }



  onMount(() => {

    // Bridge is injected by MainActivity before the page runs, but onMount is
    // the safe point to read it either way.
    initDevice()


    console.log("IS TV", device.isTv);

    notifications.refresh();
    // Pairing lives on the Rust side now, so the connection details arrive asynchronously.
    agent.start().then(() => {
      if (!agent.configured) goto("/settings");
    });
    if (updates.autoCheck) updates.check();
    // Coming back from the background: the socket may be dead without knowing it, so always
    // fetch a fresh snapshot instead of trusting the old one.
    const onVisible = () => {
      if (document.visibilityState !== "visible") return;
      agent.refresh();
      notifications.refresh(); // e.g. back from Android's notification access page
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("online", onVisible);
    return () => {
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("online", onVisible);
    };
  });

  function entryBridge(e: KeyboardEvent) {
    if (!device.isTv) return;
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const active = document.activeElement;
    if (!(active instanceof HTMLElement)) return;

    const leavingBar =
      active.closest(".topbar") && e.key === "ArrowDown";
    const leavingTabs =
      active.closest(".tabs") && e.key === "ArrowUp";
    if (!leavingBar && !leavingTabs) return;

    const main = document.querySelector<HTMLElement>("main");
    const selector =
      "button:not([disabled]), input:not([disabled]), a[href], [tabindex]:not([tabindex='-1'])";
    const visible = (el: Element) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };

    // Entering from below targets the LAST control in the page, from above the FIRST.
    const items = [...main.querySelectorAll<HTMLElement>(selector)];
    const target = (e.key === "ArrowDown" ? items : items.reverse()).find(visible);
    if (target) {
      e.preventDefault();
      target.focus(); // auto-scrolls into view — proven to work on this device
    }
  }

</script>

<svelte:body class:tv={device.isTv} onkeydown={entryBridge} />

<div class="app">
  <header class="topbar">
    <img src="/favicon.svg" alt="" class="logo" />
    <a href="/" class="title">FrameMate</a>
    <span class="spacer"></span>
    {#if battery}
      <span class="battery" class:stale>
        {Math.round(battery.level * 100)}%
        <Battery level={battery.level} charging={battery.ac_state === 2} size={18} />
      </span>
    {/if}
    {#if stale}
      <span class="stale-note">{agent.status === "connecting" ? "Updating…" : lastUpdate}</span>
    {/if}
    <span class="status {agent.status}" title={agent.status}></span>
    {#if !device.isTv && notifications.supported}
      <button
        class="bell"
        class:on={notifications.enabled}
        onclick={toggleNotifications}
        aria-pressed={notifications.enabled}
        aria-label={notifications.enabled ? "Notifications in the headset: on" : "Notifications in the headset: off"}
      >
        <Icon name={notifications.enabled ? "bell" : "bell-off"} size={20} />
      </button>
    {/if}
    <a href="/help" class="help" class:active={true} aria-label="Help" >
      <Icon name="help" size={20} />
    </a>
  </header>

  <main class:stale>
    {@render children()}
  </main>

  {#if updates.available && !updates.dismissed && page.url.pathname !== "/settings"}
    <UpdateNotice />
  {/if}

  <!-- Bottom tab bar on phones, a labelled sidebar (Steam client style) on wide windows. -->
  <nav class="tabs">
    {#each tabs as tab}
      <a href={tab.href} class:active={page.url.pathname === tab.href} aria-label={tab.label}>
        <Icon name={tab.icon} size={26} />
        <span class="tab-label">{tab.label}</span>
      </a>
    {/each}
    <a href="/help" class="sidebar-only" class:active={page.url.pathname === "/help"} aria-label="Help">
      <Icon name="help" size={26} />
      <span class="tab-label">Help</span>
    </a>
  </nav>
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100dvh;
  }
  .topbar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: calc(env(safe-area-inset-top) + 10px) var(--gutter) 10px;
    background: var(--topbar);
  }
  .logo {
    width: 30px;
    height: 30px;
  }
  .title {
    font-weight: 600;
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }
  .spacer {
    flex: 1;
  }
  .battery {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 14px;
  }
  .status {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--muted);
  }
  .status.connected {
    background: var(--green);
  }
  .status.offline,
  .status.unauthorized {
    background: var(--red);
  }
  .bell {
    display: flex;
    padding: 0;
    color: var(--muted);
    background: none;
    border: none;
  }
  .bell.on {
    color: var(--text);
  }
  /* Flex: on a text line, line-height pushes the icon off-center. */
  .help {
    display: flex;
  }
  main {
    flex: 1;
    overflow-y: auto;
    padding-bottom: 24px;
  }
  /* Delayed, so the usual quick refresh on resume doesn't flash. */
  main.stale,
  .battery.stale {
    opacity: 0.45;
    transition: opacity 0.2s 0.8s;
  }
  .stale-note {
    color: var(--muted);
    font-size: 13px;
    animation: appear 0.2s 0.8s both;
  }
  @keyframes appear {
    from {
      opacity: 0;
    }
  }
  .tabs {
    display: flex;
    background: var(--topbar);
    padding-bottom: env(safe-area-inset-bottom);
  }
  .tabs a {
    flex: 1;
    display: flex;
    justify-content: center;
    padding: 12px 0;
    color: var(--text);
    border-top: 2px solid transparent;
  }
  .tabs a.active {
    color: var(--accent);
    border-top-color: var(--accent);
  }
  .tab-label,
  .tabs .sidebar-only {
    display: none;
  }

  /* Desktop: top bar across, sidebar on the left, content on the right. */
  @media (min-width: 900px) {
    .app {
      display: grid;
      grid-template-columns: 220px minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr) auto;
      grid-template-areas:
        "top top"
        "nav main"
        "nav notice";
    }
    .topbar {
      grid-area: top;
      padding: 12px 24px;
      border-bottom: 1px solid var(--divider);
    }
    .help {
      display: none;
    }
    main {
      grid-area: main;
      padding: 4px 0 32px;
    }
    .app > :global(.notice) {
      grid-area: notice;
      margin: 0 24px 16px;
    }
    .tabs {
      grid-area: nav;
      flex-direction: column;
      gap: 2px;
      padding: 16px 0;
      border-right: 1px solid var(--divider);
    }
    .tabs a {
      flex: none;
      justify-content: flex-start;
      align-items: center;
      gap: 14px;
      padding: 10px 20px;
      color: var(--muted);
      border-top: 0;
      border-left: 3px solid transparent;
    }
    .tabs a:hover {
      color: var(--text);
      background: var(--surface);
    }
    .tabs a.active {
      color: var(--text);
      background: linear-gradient(90deg, rgb(26 159 255 / 0.18), transparent);
      border-left-color: var(--accent);
    }
    .tabs a.active :global(svg) {
      color: var(--accent);
    }
    /* The phone bar's 26px icons are too heavy next to a label. */
    .tabs a :global(.icon) {
      width: 22px !important;
      height: 22px !important;
    }
    .tab-label {
      display: inline;
      font-size: 14px;
      font-weight: 600;
      letter-spacing: 0.04em;
      text-transform: uppercase;
    }
    .tabs .sidebar-only {
      display: flex;
      margin-top: auto;
    }
  }
</style>
