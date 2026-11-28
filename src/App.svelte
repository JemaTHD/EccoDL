<script lang="ts">
  import { onMount } from "svelte";
  import {
    Link2, Search, Download, FolderOpen, Folder, Check, X, LoaderCircle, CircleAlert,
    RotateCcw, Music, ListMusic, CircleSlash, SkipForward, Plus, Wand2,
  } from "@lucide/svelte";
  import WindowControls from "./lib/components/WindowControls.svelte";
  import TagFixer from "./lib/components/TagFixer.svelte";
  import logo from "./assets/logo.png";
  import LangPicker from "./lib/components/LangPicker.svelte";
  import { i18n, t, tn, tr } from "./lib/i18n/index.svelte";
  import {
    analyze, cancelDownload, defaultFolder, engineStatus, fmtDuration, fmtTotal, installEngine,
    loadSetting, on, openFolder, pickFolder, saveSetting, startDownload, thumb, updateEngine,
    type Analysis, type EngineStatus, type Finished, type TrackEvent, type TrackState,
  } from "./lib/api";

  type Phase = "boot" | "setup" | "idle" | "ready" | "running" | "finished";

  let phase = $state<Phase>("boot");
  let mode = $state<"dl" | "tags">("dl");
  let tagFolder = $state<string>(loadSetting("tagFolder", ""));
  let fixerKey = $state(0);
  let engine = $state<EngineStatus | null>(null);
  let setupError = $state("");
  let setupPct = $state(0);
  let setupStep = $state("");

  let url = $state("");
  let busy = $state(false);
  let error = $state("");
  let result = $state<Analysis | null>(null);
  let selected = $state<Record<string, boolean>>({});
  let tracks = $state<Record<string, { state: TrackState; percent: number; message: string | null }>>({});
  let finished = $state<Finished | null>(null);
  let folder = $state("");

  let format = $state<"mp3" | "m4a">(loadSetting("format", "mp3"));
  let dest = $state<string>(loadSetting("dest", ""));
  let subfolder = $state<boolean>(loadSetting("subfolder", true));
  let playlistAlbum = $state<boolean>(loadSetting("playlistAlbum", false));

  $effect(() => saveSetting("format", format));
  $effect(() => saveSetting("dest", dest));
  $effect(() => saveSetting("subfolder", subfolder));
  $effect(() => saveSetting("playlistAlbum", playlistAlbum));
  $effect(() => saveSetting("tagFolder", tagFolder));

  function fixFolder(f: string) {
    tagFolder = f;
    fixerKey++;
    mode = "tags";
  }

  const available = $derived(result?.entries.filter((e) => e.available) ?? []);
  const chosen = $derived(available.filter((e) => selected[e.id]));
  const totalTime = $derived(chosen.reduce((s, e) => s + (e.duration ?? 0), 0));
  const allOn = $derived(available.length > 0 && chosen.length === available.length);

  const jobIds = $derived(Object.keys(tracks));
  const finishedCount = $derived(
    jobIds.filter((id) => ["done", "skipped", "error", "cancelled"].includes(tracks[id].state)).length,
  );
  const overall = $derived(
    jobIds.length
      ? jobIds.reduce((s, id) => {
          const t = tracks[id];
          if (["done", "skipped", "error", "cancelled"].includes(t.state)) return s + 100;
          if (t.state === "converting") return s + 95;
          return s + t.percent * 0.9;
        }, 0) / jobIds.length
      : 0,
  );

  onMount(() => {
    const offs: Promise<() => void>[] = [
      on<TrackEvent>("dl://track", (e) => {
        tracks[e.id] = { state: e.state, percent: e.percent, message: e.message };
      }),
      on<Finished>("dl://finished", (f) => {
        finished = f;
        phase = "finished";
      }),
      on<{ received: number; total: number }>("engine://progress", (p) => {
        setupPct = p.total ? (p.received / p.total) * 100 : 0;
      }),
      on<EngineStatus>("engine://status", (s) => (engine = s)),
      on<string>("engine://step", (s) => {
        setupStep = s;
        setupPct = 0;
      }),
    ];
    boot();
    return () => offs.forEach((p) => p.then((u) => u()));
  });

  async function boot() {
    if (!dest) dest = await defaultFolder();
    engine = await engineStatus();
    if (engine.installed) {
      phase = "idle";
      updateEngine();
    } else {
      setup();
    }
  }

  async function setup() {
    phase = "setup";
    setupError = "";
    setupPct = 0;
    try {
      engine = await installEngine();
      phase = "idle";
    } catch (e) {
      setupError = String(e);
    }
  }

  async function doAnalyze() {
    const u = url.trim();
    if (!u || busy) return;
    if (!/youtu\.?be|youtube\.com|music\.youtube/i.test(u)) {
      error = t("hero.badLink");
      return;
    }
    busy = true;
    error = "";
    try {
      const r = await analyze(u);
      result = r;
      selected = Object.fromEntries(r.entries.filter((e) => e.available).map((e) => [e.id, true]));
      tracks = {};
      finished = null;
      phase = "ready";
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function toggleAll() {
    const v = !allOn;
    selected = Object.fromEntries(available.map((e) => [e.id, v]));
  }

  async function changeFolder() {
    const p = await pickFolder(dest);
    if (p) dest = p;
  }

  async function download(only?: string[]) {
    if (!result) return;
    const ids = only ?? chosen.map((e) => e.id);
    if (!ids.length) return;
    const index = new Map(result.entries.map((e, i) => [e.id, i + 1]));
    const next: typeof tracks = only ? { ...tracks } : {};
    for (const id of ids) next[id] = { state: "queued", percent: 0, message: null };
    tracks = next;
    finished = null;
    try {
      folder = await startDownload({
        tracks: ids.map((id) => ({ id, index: index.get(id) ?? 0 })),
        format,
        dest,
        subfolder,
        isPlaylist: result.isPlaylist,
        playlistTitle: result.title,
        total: result.entries.length,
        forcePlaylistAlbum: playlistAlbum,
        channels: available.map((e) => e.channel),
        lang: i18n.lang,
      });
      phase = "running";
    } catch (e) {
      error = String(e);
    }
  }

  function retryFailed() {
    const failed = jobIds.filter((id) => tracks[id].state === "error" || tracks[id].state === "cancelled");
    download(failed);
  }

  function reset() {
    result = null;
    tracks = {};
    finished = null;
    url = "";
    error = "";
    phase = "idle";
  }

  function onPaste(e: ClipboardEvent) {
    if (phase !== "idle") return;
    const t = e.clipboardData?.getData("text") ?? "";
    if (/youtu/i.test(t) && document.activeElement?.tagName !== "INPUT") {
      url = t.trim();
      doAnalyze();
    }
  }

  const stateLabel = (s: TrackState) =>
    ({ queued: t("state.queued"), converting: t("state.converting"), skipped: t("state.skipped"), error: t("state.error") })[s as string] ?? "";

  const cover = $derived(available[0] ? thumb(available[0].id) : "");
</script>

<svelte:window onpaste={onPaste} />

<div class="app">
  <div class="ambient" aria-hidden="true">
    {#if cover}<img src={cover} alt="" />{/if}
    <span class="blob a"></span><span class="blob b"></span>
  </div>

  <header class="top" data-tauri-drag-region>
    <div class="brand" data-tauri-drag-region>
      <img src={logo} alt="" />
      <span>Ecco DL</span>
    </div>
    {#if phase !== "boot" && phase !== "setup"}
      <nav class="tabs">
        <button class:on={mode === "dl"} onclick={() => (mode = "dl")}><Download size={14} /> {t("tab.dl")}</button>
        <button class:on={mode === "tags"} onclick={() => { if (!tagFolder) tagFolder = dest; mode = "tags"; }}><Wand2 size={14} /> {t("tab.tags")}</button>
      </nav>
    {/if}
    <div class="right">
      <LangPicker />
      <WindowControls />
    </div>
  </header>

  <main>
    {#if mode === "tags" && phase !== "boot" && phase !== "setup"}
      {#key fixerKey}<TagFixer bind:folder={tagFolder} />{/key}
    {:else if phase === "boot"}
      <div class="center"><LoaderCircle size={28} class="spin" /></div>
    {:else if phase === "setup"}
      <section class="center setup glass glass-edge">
        <img src={logo} alt="" class="big-logo" />
        {#if setupError}
          <h1 class="h2">{t("setup.failTitle")}</h1>
          <p class="sub">{tr(setupError)}</p>
          <p class="sub">{t("setup.failHint")}</p>
          <button class="pill-btn primary" onclick={setup}><RotateCcw size={16} /> {t("common.retry")}</button>
        {:else}
          <h1 class="h2">{t("setup.title")}</h1>
          <p class="sub">{t("setup.text")}</p>
          <div class="bar"><span style:width="{Math.max(setupPct, 3)}%"></span></div>
          {#if setupStep}<p class="sub step">{tr(setupStep)}</p>{/if}
        {/if}
      </section>
    {:else if phase === "idle"}
      <section class="hero">
        <img src={logo} alt="" class="big-logo" />
        <h1 class="h1">{t("hero.title")}</h1>
        <p class="sub">{t("hero.text")}</p>
        <form class="search glass glass-edge" onsubmit={(e) => { e.preventDefault(); doAnalyze(); }}>
          <Link2 size={18} />
          <!-- svelte-ignore a11y_autofocus -->
          <input type="text" bind:value={url} placeholder={t("hero.placeholder")} dir="ltr" autofocus spellcheck="false" />
          <button class="pill-btn primary" type="submit" disabled={busy || !url.trim()}>
            {#if busy}<LoaderCircle size={16} class="spin" /> {t("hero.analyzing")}{:else}<Search size={16} /> {t("hero.analyze")}{/if}
          </button>
        </form>
        {#if error}<p class="error"><CircleAlert size={16} /> {tr(error)}</p>{/if}
      </section>
    {:else if result}
      <section class="head glass glass-edge">
        <img class="cover" src={cover} alt="" onerror={(ev) => ((ev.currentTarget as HTMLImageElement).style.visibility = "hidden")} />
        <div class="meta">
          <span class="kicker">{result.isPlaylist ? t("kind.playlist") : t("kind.video")}</span>
          <h1 class="h2 ellipsis" title={result.title}>{result.title}</h1>
          <p class="sub ellipsis">
            {[result.channel, tn("count.tracks", available.length), result.entries.length > available.length ? tn("count.unavailable", result.entries.length - available.length) : ""].filter(Boolean).join(" · ")}
          </p>
        </div>
        {#if phase === "ready"}
          <button class="pill-btn" onclick={reset}><Plus size={16} /> {t("btn.otherLink")}</button>
        {/if}
      </section>

      {#if phase === "ready"}
        <section class="options glass">
          <div class="opt">
            <span class="label">{t("opt.format")}</span>
            <div class="seg">
              <button class:on={format === "mp3"} onclick={() => (format = "mp3")}>MP3 <small>320 kb/s</small></button>
              <button class:on={format === "m4a"} onclick={() => (format = "m4a")}>M4A <small>{t("opt.m4a")}</small></button>
            </div>
          </div>
          <div class="opt">
            <span class="label">{t("opt.folder")}</span>
            <button class="path" onclick={changeFolder} title={t("opt.changeFolder")}>
              <Folder size={16} /><span class="ellipsis" dir="ltr">{dest}{subfolder && result.isPlaylist ? `\\${result.title}` : ""}</span>
              <span class="change">{t("common.change")}</span>
            </button>
          </div>
          {#if result.isPlaylist}
            <label class="check">
              <input type="checkbox" bind:checked={subfolder} />
              <span>{t("opt.subfolder")}</span>
            </label>
            <label class="check">
              <input type="checkbox" bind:checked={playlistAlbum} />
              <span>{t("opt.oneAlbum")} <small>{t("opt.oneAlbumHint")}</small></span>
            </label>
          {/if}
        </section>
      {:else}
        <section class="progress glass">
          {#if phase === "running"}
            <div class="row">
              <strong>{finishedCount} / {jobIds.length}</strong>
              <span class="sub">{t("run.processed")}</span>
              <span class="grow"></span>
              <button class="pill-btn" onclick={cancelDownload}><X size={16} /> {t("common.cancel")}</button>
            </div>
            <div class="bar"><span style:width="{overall}%"></span></div>
          {:else if finished}
            <div class="row">
              <span class="done-ic" class:warn={finished.failed > 0}>
                {#if finished.failed > 0}<CircleAlert size={20} />{:else}<Check size={20} />{/if}
              </span>
              <div class="summary">
                <strong>{finished.cancelled ? t("done.cancelled") : t("done.title")}</strong>
                <span class="sub">
                  {[
                    tn("done.downloaded", finished.done),
                    finished.skipped ? tn("done.skipped", finished.skipped) : "",
                    finished.failed ? tn("done.failed", finished.failed) : "",
                  ].filter(Boolean).join(" · ")}
                </span>
              </div>
              <span class="grow"></span>
              {#if finished.failed || finished.cancelled}
                <button class="pill-btn" onclick={retryFailed}><RotateCcw size={16} /> {t("common.retry")}</button>
              {/if}
              <button class="pill-btn" onclick={() => openFolder(finished?.folder || folder)}><FolderOpen size={16} /> {t("btn.openFolder")}</button>
              <button class="pill-btn" onclick={() => fixFolder(finished?.folder || folder)}><Wand2 size={16} /> {t("btn.fixMb")}</button>
              <button class="pill-btn primary" onclick={reset}><Plus size={16} /> {t("btn.newLink")}</button>
            </div>
            <p class="hint sub"><Music size={14} /> {t("done.hint")}</p>
          {/if}
        </section>
      {/if}

      <section class="list glass">
        {#if phase === "ready" && result.isPlaylist}
          <div class="list-head">
            <label class="check small">
              <input type="checkbox" checked={allOn} onchange={toggleAll} />
              <span>{tn("list.selected", chosen.length, { total: available.length })}</span>
            </label>
            <span class="sub">{fmtTotal(totalTime)}</span>
          </div>
        {/if}
        <ul>
          {#each result.entries as e, i (e.id + i)}
            {@const tk = tracks[e.id]}
            {#if phase === "ready" || tk}
              <li class:off={!e.available || (phase === "ready" && !selected[e.id])}>
                {#if phase === "ready"}
                  <input type="checkbox" disabled={!e.available} bind:checked={selected[e.id]} aria-label={t("list.select")} />
                {/if}
                <span class="num">{i + 1}</span>
                <img src={thumb(e.id)} alt="" loading="lazy" onerror={(ev) => ((ev.currentTarget as HTMLImageElement).style.visibility = "hidden")} />
                <div class="t">
                  <span class="ellipsis title"><bdi>{tr(e.title)}</bdi></span>
                  <span class="ellipsis sub">
                    {#if tk?.message}<span class:err={tk.state === "error"}>{tr(tk.message)}</span>{:else}{e.channel}{/if}
                  </span>
                </div>
                {#if tk && tk.state !== "idle"}
                  <div class="st {tk.state}">
                    {#if tk.state === "downloading"}
                      <div class="mini"><span style:width="{tk.percent}%"></span></div>
                      <span class="pct">{Math.round(tk.percent)}%</span>
                    {:else if tk.state === "converting"}
                      <LoaderCircle size={16} class="spin" /> <span>{stateLabel(tk.state)}</span>
                    {:else if tk.state === "done"}
                      <Check size={16} />
                    {:else if tk.state === "skipped"}
                      <SkipForward size={16} class="flip-rtl" /> <span>{stateLabel(tk.state)}</span>
                    {:else if tk.state === "error"}
                      <CircleAlert size={16} /> <span>{stateLabel(tk.state)}</span>
                    {:else if tk.state === "cancelled"}
                      <CircleSlash size={16} />
                    {:else}
                      <span class="sub">{stateLabel(tk.state)}</span>
                    {/if}
                  </div>
                {:else}
                  <span class="dur sub">{e.available ? fmtDuration(e.duration) : t("list.unavailable")}</span>
                {/if}
              </li>
            {/if}
          {/each}
        </ul>
      </section>

      {#if phase === "ready"}
        <div class="cta">
          {#if error}<p class="error"><CircleAlert size={16} /> {tr(error)}</p>{/if}
          <button class="pill-btn primary big" disabled={!chosen.length || !dest} onclick={() => download()}>
            <Download size={18} />
            {tn("dl.button", chosen.length, { format: format.toUpperCase() })}
          </button>
        </div>
      {/if}
    {/if}
  </main>

  {#if engine?.version}
    <footer class="sub"><ListMusic size={12} /> {t("footer.engine", { v: engine.version })}</footer>
  {/if}
</div>

<style>
  .app { position: relative; height: 100%; display: flex; flex-direction: column; overflow: hidden; }
  .ambient { position: absolute; inset: 0; z-index: 0; overflow: hidden; pointer-events: none; }
  .ambient img { position: absolute; inset: -20%; width: 140%; height: 140%; object-fit: cover; filter: blur(90px) saturate(160%); opacity: .45; transition: opacity .6s; }
  .blob { position: absolute; border-radius: 50%; filter: blur(110px); opacity: .5; }
  .blob.a { width: 520px; height: 520px; background: #1f8f6a; top: -180px; left: -140px; }
  .blob.b { width: 460px; height: 460px; background: #ff4d6d; bottom: -220px; right: -160px; opacity: .22; }

  .top { position: relative; z-index: 2; height: 46px; display: flex; align-items: center; justify-content: space-between; padding: 0 14px 0 16px; flex-shrink: 0; }
  .brand { display: flex; align-items: center; gap: 9px; font-weight: 650; font-size: 13px; color: var(--text-2); }
  .tabs { position: absolute; left: 50%; transform: translateX(-50%); display: inline-flex; background: rgba(0,0,0,.25); border-radius: 999px; padding: 3px; gap: 2px; }
  .tabs button { display: inline-flex; align-items: center; gap: 6px; padding: 5px 13px; border-radius: 999px; font-size: 12.5px; font-weight: 600; color: var(--text-2); transition: background .2s, color .2s; }
  .tabs button.on { background: rgba(255,255,255,.16); color: var(--text); }
  .right { display: flex; align-items: center; gap: 10px; }
  .brand img { width: 20px; height: 20px; border-radius: 5px; }

  main { position: relative; z-index: 1; flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 14px; padding: 6px 28px 18px; max-width: 920px; width: 100%; margin: 0 auto; }
  footer { position: relative; z-index: 1; display: flex; align-items: center; gap: 6px; justify-content: center; padding: 0 0 10px; font-size: 11px; color: var(--text-3); }

  .center { margin: auto; display: grid; place-items: center; text-align: center; gap: 12px; }
  .setup { padding: 34px 40px; border-radius: var(--radius-xl); width: min(460px, 100%); }
  .step { margin: 0; font-size: 12px; }
  .big-logo { width: 84px; height: 84px; border-radius: 20px; box-shadow: 0 18px 40px -12px rgba(0,0,0,.6); }

  .hero { margin: auto 0; display: flex; flex-direction: column; align-items: center; text-align: center; gap: 12px; padding-bottom: 40px; }
  .hero .sub { max-width: 460px; font-size: 14px; margin: 0 0 10px; }
  .search { display: flex; align-items: center; gap: 10px; width: min(640px, 100%); padding: 7px 7px 7px 18px; border-radius: 999px; color: var(--text-2); }
  .search input { flex: 1; min-width: 0; background: none; border: 0; font-size: 14px; color: var(--text); }
  .search input::placeholder { color: var(--text-3); }
  .error { display: flex; align-items: center; gap: 8px; color: #ff8a9e; margin: 4px 0 0; font-size: 13px; }

  .head { display: flex; align-items: center; gap: 16px; padding: 14px; border-radius: var(--radius-lg); }
  .cover { width: 112px; height: 63px; border-radius: 10px; object-fit: cover; background: var(--glass); flex-shrink: 0; }
  .meta { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .meta .sub { margin: 0; }
  .kicker { font-size: 11px; text-transform: uppercase; letter-spacing: .08em; color: var(--mint); font-weight: 700; }

  .options { border-radius: var(--radius-lg); padding: 14px 16px; display: grid; gap: 12px; }
  .opt { display: flex; align-items: center; gap: 14px; }
  .label { width: 64px; color: var(--text-2); font-size: 13px; flex-shrink: 0; }
  .seg { display: inline-flex; background: rgba(0,0,0,.22); border-radius: 999px; padding: 3px; gap: 2px; }
  .seg button { padding: 6px 14px; border-radius: 999px; font-weight: 600; font-size: 13px; color: var(--text-2); transition: background .2s, color .2s; }
  .seg button small { font-weight: 500; opacity: .7; margin-inline-start: 4px; }
  .seg button.on { background: rgba(255,255,255,.16); color: var(--text); }
  .path { flex: 1; min-width: 0; display: flex; align-items: center; gap: 9px; padding: 7px 8px 7px 12px; border-radius: 12px; background: rgba(0,0,0,.22); color: var(--text-2); text-align: start; }
  .path span.ellipsis { flex: 1; min-width: 0; color: var(--text); font-size: 13px; }
  .path .change { font-size: 12px; font-weight: 600; padding: 4px 10px; border-radius: 999px; background: rgba(255,255,255,.12); color: var(--text); }
  .path:hover .change { background: rgba(255,255,255,.2); }
  .check { display: flex; align-items: center; gap: 10px; font-size: 13px; color: var(--text); cursor: pointer; padding-inline-start: 78px; }
  .check small { color: var(--text-3); }
  .check.small { padding-inline-start: 0; color: var(--text-2); }
  input[type="checkbox"] { width: 16px; height: 16px; accent-color: var(--accent); cursor: pointer; flex-shrink: 0; margin: 0; }

  .progress { border-radius: var(--radius-lg); padding: 14px 16px; display: grid; gap: 10px; }
  .row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  .grow { flex: 1; }
  .summary { display: flex; flex-direction: column; gap: 2px; }
  .done-ic { width: 36px; height: 36px; border-radius: 50%; display: grid; place-items: center; background: var(--mint-soft); color: var(--mint); }
  .done-ic.warn { background: rgba(255, 180, 60, .16); color: #ffb43c; }
  .hint { display: flex; align-items: center; gap: 7px; margin: 0; font-size: 12px; }
  .bar { height: 6px; border-radius: 6px; background: rgba(255,255,255,.1); overflow: hidden; width: 100%; }
  .bar span { display: block; height: 100%; border-radius: inherit; background: linear-gradient(90deg, var(--mint), #7cf0c0); transition: width .3s var(--ease); }

  .list { flex: 1; min-height: 120px; border-radius: var(--radius-lg); display: flex; flex-direction: column; overflow: hidden; }
  .list-head { display: flex; align-items: center; justify-content: space-between; padding: 10px 16px; border-bottom: 1px solid var(--stroke-soft); }
  ul { list-style: none; margin: 0; padding: 6px; overflow-y: auto; flex: 1; }
  li { display: flex; align-items: center; gap: 12px; padding: 6px 10px; border-radius: 12px; content-visibility: auto; contain-intrinsic-size: auto 54px; transition: background .15s, opacity .2s; }
  li:hover { background: var(--glass-hover); }
  li.off { opacity: .42; }
  li img { width: 64px; height: 36px; border-radius: 6px; object-fit: cover; background: rgba(255,255,255,.06); flex-shrink: 0; }
  .num { width: 24px; text-align: end; color: var(--text-3); font-size: 12px; font-variant-numeric: tabular-nums; flex-shrink: 0; }
  .t { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .title { font-size: 13.5px; font-weight: 550; }
  .t .sub { font-size: 12px; }
  .err { color: #ff8a9e; }
  .dur { font-variant-numeric: tabular-nums; font-size: 12px; flex-shrink: 0; }
  .st { display: flex; align-items: center; gap: 7px; font-size: 12px; flex-shrink: 0; color: var(--text-2); min-width: 40px; justify-content: flex-end; }
  .st.done { color: var(--mint); }
  .st.error { color: #ff8a9e; }
  .st.skipped { color: var(--text-2); }
  .mini { width: 90px; height: 4px; border-radius: 4px; background: rgba(255,255,255,.1); overflow: hidden; }
  .mini span { display: block; height: 100%; background: var(--mint); transition: width .25s; }
  .pct { width: 34px; text-align: end; font-variant-numeric: tabular-nums; }

  .cta { display: flex; flex-direction: column; align-items: center; gap: 8px; }
  .pill-btn.big { height: 46px; padding: 0 26px; font-size: 15px; box-shadow: 0 14px 30px -10px rgba(255, 77, 109, .6); }
</style>
