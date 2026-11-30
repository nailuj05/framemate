// Injected into Steam's SharedJSContext (cdp.rs); reports one snapshot per topic via
// `__framemateEmit`. Undocumented Steam internals: guard every access, report failures as
// {topic: "error"}. Must be idempotent: it is re-evaluated on every reconnect.
(() => {
  const W = window;
  try { W.__framemate?.dispose?.(); } catch {}

  const handles = [], timers = [], cleanups = [];
  let disposed = false;
  W.__framemate = {
    dispose() {
      disposed = true;
      for (const h of handles) try { h.unregister(); } catch {}
      for (const t of timers) clearInterval(t);
      for (const c of cleanups) try { c(); } catch {}
    },
  };

  const encode = v => JSON.stringify(v, (_, x) => (typeof x === "bigint" ? String(x) : x));
  const emit = (topic, data) => {
    if (disposed) return;
    try { W.__framemateEmit(encode({ topic, data })); } catch {}
  };
  const fail = (topic, e) => emit("error", { topic, message: String(e?.message ?? e) });
  const subscribe = (topic, register, handler) => {
    try {
      const h = register((...args) => {
        try { handler(...args); } catch (e) { fail(topic, e); }
      });
      if (h?.unregister) handles.push(h);
    } catch (e) { fail(topic, e); }
  };
  const poll = (topic, ms, fn) => {
    const run = async () => {
      try {
        const data = await fn();
        if (data !== undefined) emit(topic, data);
      } catch (e) { fail(topic, e); }
    };
    run();
    timers.push(setInterval(run, ms));
  };
  const appName = appid => {
    try { return W.appStore.GetAppOverviewByAppID(Number(appid))?.display_name ?? null; } catch { return null; }
  };

  // --- battery ---
  const battery = () => subscribe("battery", cb => SteamClient.System.RegisterForBatteryStateChanges(cb), s =>
    emit("battery", {
      has_battery: s.bHasBattery,
      level: s.flLevel,
      seconds_remaining: s.nSecondsRemaining,
      ac_state: s.eACState, // 1 = on battery, 2 = on AC (observed)
      battery_state: s.eBatteryState,
    }));

  // --- downloads: this device only (other PCs show up via Remote Downloads) ---
  const isLocal = clientId => String(clientId) === "0";
  const downloads = () => {
    subscribe("downloads", cb => SteamClient.Downloads.RegisterForDownloadItems(cb), (_flag, clients) => {
      const local = (clients ?? []).filter(c => isLocal(c.remote_client_id)).flatMap(c => c.item_data ?? []);
      emit("downloads", local.map(i => ({
        appid: i.appid,
        name: appName(i.appid),
        queue_index: i.queue_index,
        active: i.active,
        paused: i.paused,
        completed: i.completed,
        completed_time: i.completed_time,
        percent: i.overall_percent_complete ?? null,
        error: i.update_error || null,
        buildid: i.buildid,
        target_buildid: i.target_buildid,
      })));
    });
    // ~1 Hz while downloading; may describe a remote client's transfer, reported as idle.
    subscribe("download_overview", cb => SteamClient.Downloads.RegisterForDownloadOverview(cb), o => {
      if (!isLocal(o.remote_client_id)) {
        emit("download_overview", { appid: null });
        return;
      }
      emit("download_overview", {
        appid: o.update_appid || null,
        name: o.update_appid ? appName(o.update_appid) : null,
        state: o.update_state || null,
        paused: o.paused,
        percent: o.overall_percent_complete,
        bytes_per_sec: o.update_network_bytes_per_second,
        peak_bytes_per_sec: o.update_peak_network_bytes_per_second,
        disc_bytes_per_sec: o.update_disc_bytes_per_second,
        eta_sec: Math.max(0, ...(o.progress ?? []).map(p => p.estimated_time_remaining_sec || 0)),
        is_install: o.update_is_install,
        is_workshop: o.update_is_workshop,
        is_shader: o.update_is_shader,
        is_upload: o.update_is_upload,
        throttle_bytes_per_sec: o.download_throttle_rate,
      });
    });
  };

  // --- running apps ---
  const runningApps = () =>
    Array.from(W.SteamUIStore?.RunningApps ?? [], a => ({ appid: a.appid, name: a.display_name ?? appName(a.appid) }));
  const apps = () => {
    poll("running_apps", 5000, runningApps);
    subscribe("last_app_event", cb => SteamClient.GameSessions.RegisterForAppLifetimeNotifications(cb), n => {
      emit("last_app_event", { appid: n.unAppID, name: appName(n.unAppID), running: n.bRunning, at_ms: Date.now(), raw: n });
      setTimeout(() => emit("running_apps", runningApps()), 500);
    });
  };

  // --- VR devices. openvr.h property ids: 1001 ModelNumber, 1002 SerialNumber,
  // 1011 DeviceIsCharging, 1012 DeviceBatteryPercentage, 1029 DeviceClass ---
  let vrPaths = [];
  const vrDevice = async path => {
    const P = SteamClient.OpenVR.DeviceProperties;
    const get = async (fn, id) => { try { return await P[fn](path, id); } catch { return null; } };
    let connected = null;
    try { connected = await SteamClient.OpenVR.Device.BIsConnected(path); } catch {}
    return {
      path,
      model: await get("GetStringDeviceProperty", 1001),
      serial: await get("GetStringDeviceProperty", 1002),
      device_class: await get("GetInt32DeviceProperty", 1029), // 1 = HMD, 2 = controller
      battery: await get("GetFloatDeviceProperty", 1012),
      charging: await get("GetBoolDeviceProperty", 1011),
      connected,
    };
  };
  const vrDevices = () => Promise.all(vrPaths.map(vrDevice));
  const vr = () => {
    subscribe("vr_devices", cb => SteamClient.OpenVR.RegisterForVRTrackedDevices(cb), paths => {
      vrPaths = Array.isArray(paths) ? paths : [];
      vrDevices().then(d => emit("vr_devices", d), e => fail("vr_devices", e));
    });
    poll("vr_devices", 15000, () => (vrPaths.length ? vrDevices() : undefined));

    const state = {};
    subscribe("vr_state", cb => SteamClient.OpenVR.RegisterForHMDActivityLevelChanged(cb), level => {
      state.hmd_activity = level;
      emit("vr_state", { ...state });
    });
    subscribe("vr_state", cb => SteamClient.OpenVR.RegisterForVRSceneAppChange(cb), appid => {
      state.scene_appid = appid || null;
      state.scene_app_name = appid ? appName(appid) : null;
      emit("vr_state", { ...state });
    });
  };

  // --- network, perf, system, user (polled) ---
  const stores = () => {
    poll("network", 10000, () => {
      const n = W.SystemNetworkStore, d = W.SystemPerfStore?.msgDiagnosticInfo;
      return {
        connected: n?.hasNetworkConnection ?? null,
        internet: n?.hasInternetConnection ?? null,
        steam: n?.hasSteamConnection ?? null,
        wifi_enabled: n?.isWifiEnabled ?? null,
        interfaces: (d?.interfaces ?? [])
          .filter(i => i.name !== "lo" && Number(i.rx_bytes_total) > 0)
          .map(i => ({
            name: i.name,
            rx_bytes_per_sec: i.rx_bytes_per_sec,
            tx_bytes_per_sec: i.tx_bytes_per_sec,
            rx_bytes_total: String(i.rx_bytes_total),
            tx_bytes_total: String(i.tx_bytes_total),
          })),
      };
    });
    poll("perf", 15000, () => {
      const p = W.SystemPerfStore, a = p?.msgState?.settings?.per_app ?? {};
      return {
        battery_temp_c: p?.nBatteryTemperatureC ?? null,
        current_game_id: p?.nCurrentGameID != null ? String(p.nCurrentGameID) : null,
        tdp_limit_w: a.is_tdp_limit_enabled ? a.tdp_limit : null,
        fps_limit: a.is_fps_limit_enabled ? a.fps_limit : null,
        low_latency_mode: a.is_low_latency_mode_enabled ?? null,
      };
    });
    poll("system_info", 600000, async () => {
      const s = await SteamClient.System.GetSystemInfo();
      return {
        os: s.sOSName,
        os_version: s.sOSVersionId,
        os_variant: s.sOSVariantId,
        os_build: s.sOSBuildId,
        kernel: s.sKernelVersion,
        hostname: s.sHostname,
        product: s.sProductVendor,
        steam_version: s.nSteamVersion,
        steam_build_date: s.sSteamBuildDate,
        gpu: s.sVideoCardName,
        gpu_driver: s.sVideoDriverVersion,
        cpu_cores: s.nCPULogicalCores,
        ram_mb: s.nSystemRAMSizeMB,
      };
    });
    poll("user", 60000, () => {
      const u = W.App?.m_CurrentUser, p = W.g_FriendsUIApp?.FriendStore?.self?.persona;
      return {
        account_name: u?.strAccountName ?? null,
        persona_name: p?.m_strPlayerName ?? null,
        persona_state: p?.m_ePersonaState ?? null, // 0 offline, 1 online, 2 busy, 3 away, ...
        offline_mode: u?.bIsOfflineMode ?? null,
      };
    });
  };

  // --- notifications in the headset: Steam's own toast queue, rendered by our component ---
  // Steam has no toast type for free text (each type has a fixed renderer), so creating the
  // element for its renderer is intercepted for notifications that carry `framemate`. Steam
  // still does the rest: queue, sound, the SteamVR notification overlay ("SteamVR -
  // Notifications"), "disable all toasts" and suppression while the headset is asleep.
  // The same renderer draws the dashboard's notification list (tray), so each notification
  // also gets a tray entry there: Steam clears its "new" mark 10 min after the list was first
  // opened and drops it 48 h later; tapping it removes it. In memory only (gone with Steam).
  // Modules are found by shape, never by id or name (both change with every Steam build).
  // Steam's UI has shipped as webpack (`webpackChunksteamui`) and, since the client beta of late
  // Nov 2026 (CLSTAMP 11272995), as Vite ES modules (`chunk~<hash>.js`, no webpack global).
  const LOGO = "data:image/svg+xml;charset=utf-8," + encodeURIComponent("__FRAMEMATE_LOGO_SVG__");
  const source = f => { try { return Function.prototype.toString.call(f); } catch { return ""; } };
  const webpackModules = () => {
    let require;
    W.webpackChunksteamui.push([[Symbol("framemate")], {}, r => { require = r; }]);
    // Steams runtime exposes no module cache (`require.c`), require every id (like decky) also evaluate modules Steam hadnt run yet
    return Object.keys(require?.m ?? {})
      .map(id => { try { return require(id); } catch { return null; } });
  };
  // Vite: re-importing a module by its exact URL yields the instance Steam already runs. The
  // entry's static imports (modulepreload links) hold the libraries, among them React's
  // jsx-runtime, bundled as CommonJS behind a lazy `() => module.exports` export. Its exports
  // object is plain and mutable, and Steam's code reads `Y.jsx` at each call, so patching works.
  const viteModules = async () => {
    const urls = new Set();
    for (const l of document.querySelectorAll('link[rel="modulepreload"][href]')) urls.add(l.href);
    for (const s of document.querySelectorAll('script[type="module"][src]')) urls.add(s.src);
    const found = [];
    for (const url of urls) {
      let ns;
      try { ns = await import(url); } catch { continue; }
      for (const key of Object.keys(ns)) {
        let v;
        try { v = ns[key]; } catch { continue; }
        if (typeof v === "function" && v.length === 0 && /\.exports\b/.test(source(v))) {
          try { v = v(); } catch { continue; }
        }
        found.push(v);
      }
    }
    return found;
  };
  const bundler = () => (W.webpackChunksteamui ? "webpack" : document.querySelector('script[type="module"][src]') ? "vite" : null);

  // What the module scan finds, kept per JS context:
  // requiring every module again on each re-injection (agent reconnects) would be slow
  const findToastParts = async () => {
    const kind = bundler();
    const loaded = (kind === "webpack" ? webpackModules() : await viteModules())
      .filter(e => e && typeof e === "object");
    const runtimes = loaded.filter(e => typeof e.jsx === "function" && typeof e.jsxs === "function" && "Fragment" in e);
    // Steam's toast CSS module (webpack only; Vite inlines class names): optional, else inline styles
    const css = loaded.map(e => (e.ShortTemplate ? e : e.default)).find(e => e?.ShortTemplate && e.ShortLogoDimensions && e.Title && e.Body) ?? null;
    // toasts borrow "download complete" type. must be a real type
    // webpack passes it as an enum member (`x.y.Member`), Vite as a literal (`1`)
    const store = Object.getPrototypeOf(W.NotificationStore);
    const arg = f => /\.OnNotification\([^,]+,([^,]+),/.exec(source(f))?.[1];
    const member = f => /^[\w$]+\.[\w$]+\.([\w$]+)$/.exec(arg(f) ?? "")?.[1];
    let type = /^\d+$/.test(arg(store.TestDownloadComplete) ?? "") ? Number(arg(store.TestDownloadComplete)) : undefined;
    const typeKey = member(store.TestDownloadComplete), checkKey = member(store.TestFriendMessage);
    for (const e of type === undefined && typeKey && checkKey ? loaded : []) {
      for (const key of Object.keys(e)) {
        let v;
        try { v = e[key]; } catch { continue; }
        if (v && typeof v === "object" && Number.isInteger(v[typeKey]) && Number.isInteger(v[checkKey])) type ??= v[typeKey];
      }
    }
    if (!runtimes.length || type === undefined) {
      throw new Error(`toast hook (Steam ${W.CLSTAMP ?? "?"}, ${kind} bundle, ${loaded.length} modules): jsx runtimes ${runtimes.length}, type ${type}`);
    }
    return { runtimes, css, type };
  };

  // Steam's short toast template (CSS from client 11272995), for when its CSS module isn't reachable.
  const ellipsis = { whiteSpace: "nowrap", textOverflow: "ellipsis", overflow: "hidden" };
  const STYLE = {
    root: { backgroundColor: "#0e141b", display: "flex", flexDirection: "row", alignItems: "center", width: 300, height: 40, padding: 0, boxShadow: "0 0 20px #00000080" },
    twoLine: { height: "auto", maxHeight: 60 },
    logo: { flexShrink: 0, width: 40, height: 40 },
    content: { minWidth: 0, margin: "5px 12px" },
    header: { display: "flex", flexDirection: "row", height: 14, lineHeight: "14px" },
    title: { ...ellipsis, color: "#fff", fontFamily: "Motiva Sans, Arial, Helvetica, sans-serif", fontSize: 11, fontWeight: 500 },
    body: { ...ellipsis, color: "#b8bcbf", fontFamily: "Motiva Sans, Helvetica, sans-serif", fontSize: 12, lineHeight: "16px", height: 16 },
    bodyTwoLine: { whiteSpace: "normal", WebkitLineClamp: 2, WebkitBoxOrient: "vertical", display: "-webkit-box", height: "auto" },
  };

  const toasts = async () => {
    const { runtimes, css, type } = await (W.__framemateToastParts ??=
      findToastParts().catch(e => { delete W.__framemateToastParts; throw e; }));
    if (disposed) return;
    const { jsx, jsxs } = runtimes[0]; // originals, taken before patching
    const cx = (...names) => names.filter(Boolean).join(" ");
    // Steam's classes when its CSS module was found, else the same look as inline styles.
    const look = (classes, ...styles) => (css ? { className: cx(...classes.map(c => c && css[c])) } : { style: Object.assign({}, ...styles) });
    // Same markup as Steam's own short toast template.
    const ours = group => group?.notifications?.findLast?.(n => n?.framemate)?.framemate;
    const Toast = ({ group, onDismiss }) => {
      const n = ours(group);
      return jsxs("div", {
        ...look(["ShortTemplate", n.body && "TwoLine"], STYLE.root, n.body && STYLE.twoLine),
        // Toasts come with onDismiss; tray entries don't, there a tap marks it read (removes it).
        onClick: () => (onDismiss ? onDismiss() : W.NotificationStore.RemoveGroupFromTray(group)),
        children: [
          jsx("div", {
            ...look(["ShortLogoDimensions"], STYLE.logo),
            children: jsx("img", { src: n.icon || LOGO, style: { width: "100%", height: "100%", objectFit: "contain" } }),
          }),
          jsxs("div", {
            ...look(["Content"], STYLE.content),
            children: [
              jsx("div", { ...look(["Header"], STYLE.header), children: jsx("div", { ...look(["Title"], STYLE.title), children: n.title }) }),
              n.body ? jsx("div", { ...look(["Body"], STYLE.body, STYLE.bodyTwoLine), children: n.body }) : null,
            ],
          }),
        ],
      });
    };

    // Swapped: any component element created with one of our groups. That's Steam's toast
    // renderer (toast + tray) and the tray's lazy wrapper around it; the toast container gets
    // `notification`, not `group`. Matching by prop instead of by renderer identity also means
    // Steam's renderer never sees our `data: {}` (it would throw and take the VR popup down).
    for (const runtime of runtimes) {
      for (const name of ["jsx", "jsxs"]) {
        const original = runtime[name];
        const wrapper = function (type, props) {
          if (!disposed && type !== Toast && (typeof type === "function" || (type && typeof type === "object")) && ours(props?.group)) {
            return original.call(this, Toast, props, ...[...arguments].slice(2));
          }
          return original.apply(this, arguments);
        };
        runtime[name] = wrapper;
        // If something wrapped it again on top of us, `disposed` turns ours into a passthrough.
        cleanups.push(() => { if (runtime[name] === wrapper) runtime[name] = original; });
      }
    }

    // Our tray entries can't outlive the hook: Steam's own renderer can't draw them. A disposed
    // instance hands them to the next one (re-injected right after), which puts them back.
    const tray = W.NotificationStore.m_rgNotificationTray;
    const kept = W.__framemateTray;
    delete W.__framemateTray;
    if (Array.isArray(kept) && kept.length) {
      tray.unshift(...kept);
      W.NotificationStore.m_cbkNotificationTray.Dispatch(tray);
    }
    cleanups.push(() => {
      const mine = tray.filter(g => ours(g));
      if (!mine.length) return;
      W.__framemateTray = mine;
      for (let i = tray.length - 1; i >= 0; i--) if (ours(tray[i])) tray.splice(i, 1);
      W.NotificationStore.m_cbkNotificationTray.Dispatch(tray);
    });

    const text = (v, max) => String(v ?? "").slice(0, max);
    // Only images: arbitrary URL would let a caller make Steams UI fetch it
    const image = v => (typeof v === "string" && /^data:image\/(png|jpeg|webp|svg\+xml)[;,]/.test(v) ? v : null);
    // sound follows borrowed types config and users toast sound setting
    // returns {id, suppressed, saved}: suppressed = the headset is asleep, so Steam drops the
    // toast; saved = it's in the notification list (also while asleep)
    W.__framemate.notify = ({ title, body, icon, duration_ms = 6000 } = {}) => {
      const store = W.NotificationStore;
      const id = store.m_nNextTestNotificationID++;
      const suppressed = !!store.BShouldSupressToasts();
      store.ProcessNotification(
        // bEnableInReducedUI: the Frame runs Steam in "reduced UI" mode, which drops other toasts
        { showToast: true, playSound: true, sound: 6 /* ToastMisc */, eFeature: 0, bCritical: false,
          fnTray: (notification, list) => list.unshift({ eType: notification.eType, notifications: [notification] }),
          bEnableInReducedUI: true,
          toastDurationMS: Math.min(Math.max(Number(duration_ms) || 6000, 2000), 15000) },
        { notificationID: id, rtCreated: Math.floor(Date.now() / 1000), eType: type, nToastDurationMS: 0,
          eSource: 1, data: {}, bNewIndicator: true,
          framemate: { title: text(title, 120), body: text(body, 500), icon: image(icon) } },
        0 /* New */);
      const saved = store.m_rgNotificationTray.some(g => g.notifications?.[0]?.notificationID === id);
      return { id, suppressed, saved };
    };
  };

  // Steam's stores load after the context is created; wait for them.
  const start = () => {
    if (disposed) return;
    if (typeof SteamClient === "undefined" || !W.appStore || !W.SteamUIStore) {
      timers.push(setTimeout(start, 2000));
      return;
    }
    for (const section of [battery, downloads, apps, vr, stores]) {
      try { section(); } catch (e) { fail(section.name, e); }
    }
    startToasts();
  };
  // Toasts wait for their own prerequisites, so a Steam change there only costs the toasts.
  const startToasts = (tries = 0) => {
    if (disposed) return;
    if (!W.NotificationStore || !bundler()) {
      if (tries < 30) timers.push(setTimeout(() => startToasts(tries + 1), 2000));
      else fail("toasts", new Error(`NotificationStore ${!!W.NotificationStore} or Steam's UI bundle (webpack/vite) not found (Steam ${W.CLSTAMP ?? "?"})`));
      return;
    }
    toasts().catch(e => fail("toasts", e));
  };
  start();
  return "framemate shim installed";
})()
