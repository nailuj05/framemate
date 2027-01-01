<script lang="ts">
  // Live headset view (lib/player.ts: WebCodecs for low latency, MSE as the fallback).
  // The agent only captures while someone watches, so leaving this page stops it.
  import { onDestroy, onMount } from "svelte";
  import { pushState } from "$app/navigation";
  import { page } from "$app/state";
  import { agent } from "$lib/agent.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import Row from "$lib/components/Row.svelte";
  import Section from "$lib/components/Section.svelte";
  import { startPlayer, type PlayerMode } from "$lib/player";
  import { startAudio } from "$lib/audio";
  import type { StreamQuality } from "$lib/types";

  const QUALITIES: { id: StreamQuality; label: string }[] = [
    { id: "high", label: "High" },
    { id: "medium", label: "Medium" },
    { id: "low", label: "Low" },
  ];
  /** OpenVR's EDeviceActivityLevel for a headset that went to sleep. */
  const STANDBY = 3;

  let video: HTMLVideoElement;
  let canvas: HTMLCanvasElement;
  let status = $state("Connecting…");
  // Connected, but the agent has sent nothing for a few seconds.
  let stalled = $state(false);
  let mode = $state<PlayerMode | null>(null);
  let player: ReturnType<typeof startPlayer> | undefined;
  // Audio is opt-in
  let audioOn = $state(false);
  let audioStatus = $state("");
  let audioContext: AudioContext | undefined;
  let audio: { close(): void } | undefined;
  const stats = $derived(agent.state?.stream);
  // A setting of the Frame, like the gaze highlight: every viewer gets the same picture.
  const quality = $derived(agent.state?.stream_quality);
  const asleep = $derived(agent.state?.steam.topics.vr_state?.hmd_activity === STANDBY);
  // Why there is no (moving) picture; "" while there is one.
  const notice = $derived.by(() => {
    if (!stalled) return status;
    // The Frame is encoding frames, they just don't arrive.
    if (stats && stats.fps > 0) return "The picture isn't getting through. Waiting…";
    if (agent.state && !agent.state.steam.connected) return "Steam isn't running on the Frame. Waiting…";
    if (asleep) return "The headset is asleep.";
    return "No picture from SteamVR. Waiting…";
  });
  // Opt-in on the Frame's side: the circle is drawn into the one picture every viewer gets.
  const gaze = $derived(agent.state?.gaze);
  const gazeText = $derived.by(() => {
    if (!gaze?.enabled) return "Off";
    switch (gaze.status) {
      case "tracking":
        return "On";
      case "no_eyes":
        return "On (no eyes found)";
      case "unsupported":
      case "error":
        return gaze.detail ?? "Unavailable";
      default:
        return "Starting…";
    }
  });
  const fullscreen = $derived(!!page.state.fullscreen);

  // Fullscreen is shallow history entry
  function enterFullscreen() {
    pushState("", { fullscreen: true });
  }

  function applyFullscreen(enabled: boolean) {
    if (window.FrameMateAndroid) {
      window.FrameMateAndroid.setFullscreen(enabled);
    } else if (enabled && !document.fullscreenElement) {
      document.documentElement.requestFullscreen?.().catch(() => {});
    } else if (!enabled && document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    }
  }

  $effect(() => applyFullscreen(fullscreen));

  // Leaving browser fullscreen via Esc: drop our history entry too.
  function onFullscreenChange() {
    if (!document.fullscreenElement && page.state.fullscreen) history.back();
  }

  function play() {
    player?.close();
    stalled = false;
    player = startPlayer({
      url: agent.socketUrl("/api/stream/ws"),
      video,
      canvas,
      onStatus: text => (status = text),
      onMode: m => (mode = m),
      onStalled: value => (stalled = value),
    });
  }

  function listen() {
    audio?.close();
    audioStatus = "Connecting…";
    audio = startAudio({
      url: agent.socketUrl("/api/stream/audio/ws"),
      context: audioContext!,
      onStatus: text => (audioStatus = text),
    });
  }

  function setQuality(id: StreamQuality) {
    // The agent restarts the stream for it; the player reconnects by itself.
    if (id !== quality) player?.send(`quality ${id}`);
  }

  function toggleGaze() {
    player?.send(gaze?.enabled ? "gaze off" : "gaze on");
  }

  function toggleAudio() {
    audioOn = !audioOn;
    if (audioOn) {
      audioContext ??= new AudioContext({ latencyHint: "interactive" });
      audioContext.resume().catch(() => {});
      listen();
    } else {
      audio?.close();
      audio = undefined;
      audioStatus = "";
      audioContext?.suspend().catch(() => {});
    }
  }

  // In the background the socket dies or, worse, keeps the Frame capturing for nobody:
  // stop it, and start fresh (new keyframe, no stale buffer) when the app comes back.
  function onVisibilityChange() {
    player?.close();
    player = undefined;
    stalled = false; // a closed player reports nothing more
    audio?.close();
    audio = undefined;
    if (document.visibilityState === "visible") {
      status = "Connecting…";
      play();
      if (audioOn) {
        audioContext?.resume().catch(() => {});
        listen();
      }
    }
  }

  onMount(play);
  onDestroy(() => {
    if (fullscreen) applyFullscreen(false);
    player?.close();
    audio?.close();
    audioContext?.close().catch(() => {});
  });
</script>

<svelte:document onfullscreenchange={onFullscreenChange} onvisibilitychange={onVisibilityChange} />

<div class="page mirror">
<div class="player" class:fullscreen>
  <video bind:this={video} autoplay muted playsinline hidden></video>
  <canvas bind:this={canvas} hidden></canvas>
  {#if notice}
    <div class="overlay" class:stalled role="status">{notice}</div>
  {:else if asleep}
    <!-- A sleeping headset still sends the odd, black frame. -->
    <div class="badge" role="status">Headset asleep</div>
  {/if}
  <button class="control sound" onclick={toggleAudio} aria-label={audioOn ? "Mute" : "Play sound"} aria-pressed={audioOn}>
    <Icon name={audioOn ? "volume" : "volume-off"} size={22} />
  </button>
  {#if gaze}
    <button class="control gaze" onclick={toggleGaze} aria-label={gaze.enabled ? "Hide gaze highlight" : "Show gaze highlight"} aria-pressed={gaze.enabled}>
      <Icon name={gaze.enabled ? "eye" : "eye-off"} size={22} />
    </button>
  {/if}
  {#if fullscreen}
    <button class="control exit" onclick={() => history.back()} aria-label="Exit fullscreen">
      <Icon name="back" size={22} />
    </button>
  {:else}
    <button class="control enter" onclick={enterFullscreen} aria-label="Fullscreen">
      <svg viewBox="0 0 36 36" width="22" height="22" fill="currentColor" aria-hidden="true">
        <path d="M4 4h11v4H8v7H4zM21 4h11v11h-4V8h-7zM4 21h4v7h7v4H4zM28 21h4v11H21v-4h7z" />
      </svg>
    </button>
  {/if}
</div>

<div class="stats">
<Section title="Mirroring">
  {#if quality}
    <Row label="Quality">
      <span class="segments" role="radiogroup" aria-label="Quality">
        {#each QUALITIES as q (q.id)}
          <button role="radio" aria-checked={quality === q.id} onclick={() => setQuality(q.id)}>{q.label}</button>
        {/each}
      </span>
    </Row>
  {/if}
  <Row label="Resolution" value={stats ? `${stats.width}×${stats.height}` : null} />
  <Row label="Frame rate" value={stats ? `${stats.fps.toFixed(0)} fps (headset ${stats.source_fps.toFixed(0)})` : null} />
  <Row label="Bitrate" value={stats ? `${(stats.kbit_per_sec / 1000).toFixed(1)} Mbit/s` : null} />
  <Row label="Viewers" value={stats?.viewers} />
  <Row label="Audio" value={audioOn ? audioStatus || "On" : "Off"} />
  {#if gaze}<Row label="Gaze highlight" value={gazeText} />{/if}
  <Row label="Player" value={mode === "webcodecs" ? "WebCodecs (low latency)" : mode === "mse" ? "Media Source (buffered)" : null} />
</Section>
<p class="hint muted">Mirroring only runs while someone watches. A sleeping headset shows black frames.</p>
{#if quality}<p class="hint muted">Quality applies to every viewer. Medium and Low send a smaller picture with less data, which helps when the picture stutters on weak Wi-Fi.</p>{/if}
{#if gaze?.enabled}<p class="hint muted">The gaze highlight shows every viewer where the wearer is looking.</p>{/if}
</div>
</div>

<style>
  .player {
    position: relative;
    background: #000;
    aspect-ratio: 16 / 9;
  }
  video,
  canvas {
    width: 100%;
    height: 100%;
    display: block;
    object-fit: contain;
  }
  [hidden] {
    display: none;
  }
  .player.fullscreen {
    position: fixed;
    inset: 0;
    z-index: 10;
    aspect-ratio: auto;
  }
  .control {
    position: absolute;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border: 0;
    border-radius: 2px;
    background: rgb(0 0 0 / 0.5);
    color: #fff;
  }
  .enter {
    right: 8px;
    bottom: 8px;
  }
  .sound {
    left: 8px;
    bottom: 8px;
  }
  .gaze {
    left: 60px;
    bottom: 8px;
  }
  .exit {
    left: 12px;
    top: 12px;
  }
  .overlay {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 0 16px;
    text-align: center;
    color: var(--muted);
  }
  /* Over the last frame, which is still standing: dimmed, so it doesn't pass for live. */
  .overlay.stalled {
    background: rgb(0 0 0 / 0.7);
    color: var(--text);
  }
  .badge {
    position: absolute;
    top: 8px;
    left: 50%;
    transform: translateX(-50%);
    padding: 4px 10px;
    border-radius: 2px;
    background: rgb(0 0 0 / 0.5);
    color: #fff;
    font-size: 13px;
  }
  .segments {
    display: inline-flex;
    gap: 1px;
    background: var(--divider);
    border: 1px solid var(--track);
    border-radius: 2px;
  }
  .segments button {
    min-height: 32px;
    padding: 0 12px;
    border: 0;
    background: var(--surface);
    color: var(--muted);
    cursor: pointer;
  }
  .segments button[aria-checked="true"] {
    background: var(--accent);
    color: #fff;
  }
  .hint {
    padding: 12px var(--gutter);
    font-size: 13px;
  }
  /* Desktop: the picture takes the room, the numbers sit beside it. */
  @media (min-width: 900px) {
    .page.mirror {
      display: grid;
      grid-template-columns: minmax(0, 1fr) 320px;
      gap: 28px;
      align-items: start;
    }
    .player:not(.fullscreen) {
      margin-top: 20px;
      max-height: calc(100dvh - 140px);
      border: 1px solid var(--divider);
    }
    .hint {
      padding: 12px 0;
    }
  }
</style>
