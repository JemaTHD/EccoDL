<script lang="ts">
  import { onMount } from "svelte";
  import {
    Folder, Search, LoaderCircle, CircleAlert, Check, X, FileSpreadsheet, RefreshCw, Wand2, Undo2, ShieldCheck,
  } from "@lucide/svelte";
  import {
    mbAnalyze, mbApply, mbCancel, mbCsvPath, mbLoad, mbRestore, on, openFolder, pickFolder,
    type ApplyResult, type MbProgress, type Proposal,
  } from "../api";
  import { t, tn, tr } from "../i18n/index.svelte";

  let { folder = $bindable() }: { folder: string } = $props();

  type Phase = "idle" | "working" | "results" | "applied";
  let phase = $state<Phase>("idle");
  let rows = $state<Proposal[]>([]);
  let picked = $state<Record<string, boolean>>({});
  let filter = $state<"all" | "sur" | "a_verifier" | "non_trouve">("all");
  let progress = $state<MbProgress | null>(null);
  let error = $state("");
  let result = $state<ApplyResult | null>(null);
  let info = $state("");

  const count = (s: string) => rows.filter((p) => p.statut === s).length;
  const shown = $derived(filter === "all" ? rows : rows.filter((p) => p.statut === filter));
  const applicable = $derived(shown.filter((p) => p.mbid_recording));
  const nPicked = $derived(rows.filter((p) => picked[p.chemin] && p.mbid_recording).length);
  const allShownOn = $derived(applicable.length > 0 && applicable.every((p) => picked[p.chemin]));
  const pct = $derived(progress && progress.total ? (progress.done / progress.total) * 100 : 0);

  onMount(() => {
    const off = on<MbProgress>("mb://progress", (p) => (progress = p));
    load();
    return () => off.then((u) => u());
  });

  function setProps(list: Proposal[]) {
    rows = list;
    picked = Object.fromEntries(list.map((p) => [p.chemin, p.appliquer.trim().toLowerCase() === "oui"]));
  }

  async function load() {
    error = "";
    result = null;
    if (!folder) return;
    const list = await mbLoad(folder).catch(() => null);
    if (list && list.length) {
      setProps(list);
      phase = "results";
      info = t("tags.loaded");
    } else {
      rows = [];
      phase = "idle";
      info = "";
    }
  }

  async function changeFolder() {
    const p = await pickFolder(folder);
    if (p) {
      folder = p;
      load();
    }
  }

  async function analyzeNow() {
    phase = "working";
    error = "";
    info = "";
    progress = null;
    try {
      setProps(await mbAnalyze(folder));
      phase = "results";
    } catch (e) {
      error = String(e);
      phase = rows.length ? "results" : "idle";
    }
  }

  async function applyNow() {
    const chemins = rows.filter((p) => picked[p.chemin] && p.mbid_recording).map((p) => p.chemin);
    phase = "working";
    error = "";
    progress = null;
    try {
      result = await mbApply(folder, chemins);
      phase = "applied";
    } catch (e) {
      error = String(e);
      phase = "results";
    }
  }

  async function restore() {
    error = "";
    try {
      const n = await mbRestore(folder);
      info = tn("tags.restored", n);
      result = null;
      phase = "results";
    } catch (e) {
      error = String(e);
    }
  }

  function toggleShown() {
    const v = !allShownOn;
    const next = { ...picked };
    for (const p of applicable) next[p.chemin] = v;
    picked = next;
  }

  const label = (s: string) => (["sur", "a_verifier", "non_trouve"].includes(s) ? t(`badge.${s}`) : s);
  const minutes = (n: number) => Math.max(1, Math.round((n * 3) / 60));
</script>

<section class="intro glass glass-edge">
  <div class="row">
    <div class="ic"><Wand2 size={20} /></div>
    <div class="txt">
      <strong>{t("tags.title")}</strong>
      <span class="sub">{t("tags.text")}</span>
    </div>
  </div>
  <div class="opt">
    <button class="path" onclick={changeFolder} disabled={phase === "working"} title={t("opt.changeFolder")}>
      <Folder size={16} /><span class="ellipsis" dir="ltr">{folder || t("tags.chooseFolder")}</span><span class="change">{t("common.change")}</span>
    </button>
    {#if phase !== "working"}
      <button class="pill-btn" class:primary={phase === "idle"} onclick={analyzeNow} disabled={!folder}>
        {#if phase === "idle"}<Search size={16} /> {t("tags.analyze")}{:else}<RefreshCw size={16} /> {t("tags.reanalyze")}{/if}
      </button>
    {/if}
  </div>
  <p class="note sub"><ShieldCheck size={13} /> {t("tags.note")}</p>
</section>

{#if error}<p class="error"><CircleAlert size={16} /> {tr(error)}</p>{/if}

{#if phase === "working"}
  <section class="work glass">
    <div class="row">
      <LoaderCircle size={18} class="spin" />
      <strong>
        {#if !progress || progress.phase === "scan"}{t("tags.reading")}
        {:else if progress.phase === "search"}{t("tags.searching", { done: progress.done, total: progress.total })}
        {:else}{t("tags.writing", { done: progress.done, total: progress.total })}{/if}
      </strong>
      <span class="grow"></span>
      <button class="pill-btn" onclick={mbCancel}><X size={16} /> {t("common.cancel")}</button>
    </div>
    <div class="bar"><span style:width="{Math.max(pct, 2)}%"></span></div>
    {#if progress?.current}<p class="sub ellipsis cur" dir="auto">{progress.current}</p>{/if}
    {#if progress?.phase === "search"}
      <p class="sub cur">{t("tags.eta", { n: minutes(progress.total - progress.done) })}</p>
    {/if}
  </section>
{:else if phase === "applied" && result}
  <section class="work glass">
    <div class="row">
      <span class="done-ic" class:warn={result.failed.length > 0}><Check size={20} /></span>
      <div class="txt">
        <strong>{tn("tags.fixed", result.changed)}</strong>
        <span class="sub">{[tn("tags.covers", result.covers), result.failed.length ? tn("done.failed", result.failed.length) : ""].filter(Boolean).join(" · ")}. {t("tags.rescanEcco")}</span>
      </div>
      <span class="grow"></span>
      <button class="pill-btn" onclick={restore}><Undo2 size={16} class="flip-rtl" /> {t("tags.restore")}</button>
      <button class="pill-btn" onclick={() => (phase = "results")}>{t("tags.showList")}</button>
    </div>
    {#if result.failed.length}
      <ul class="fails">{#each result.failed as f}<li class="sub" dir="auto">{tr(f)}</li>{/each}</ul>
    {/if}
  </section>
{:else if phase === "results"}
  {#if info}<p class="sub info">{info}</p>{/if}
  <section class="list glass">
    <div class="head">
      <div class="chips">
        <button class:on={filter === "all"} onclick={() => (filter = "all")}>{t("tags.all")} <b>{rows.length}</b></button>
        <button class:on={filter === "sur"} onclick={() => (filter = "sur")}>{t("tags.sure")} <b>{count("sur")}</b></button>
        <button class:on={filter === "a_verifier"} onclick={() => (filter = "a_verifier")}>{t("tags.check")} <b>{count("a_verifier")}</b></button>
        <button class:on={filter === "non_trouve"} onclick={() => (filter = "non_trouve")}>{t("tags.notFound")} <b>{count("non_trouve")}</b></button>
      </div>
      <span class="grow"></span>
      <button class="mini-btn" onclick={async () => openFolder(await mbCsvPath(folder))} title={t("tags.openCsv")}><FileSpreadsheet size={15} /> CSV</button>
      <button class="mini-btn" onclick={load} title={t("tags.reloadHint")}><RefreshCw size={15} /> {t("tags.reload")}</button>
    </div>
    {#if applicable.length}
      <label class="all sub"><input type="checkbox" checked={allShownOn} onchange={toggleShown} /> {t("tags.checkAll")}</label>
    {/if}
    <ul>
      {#each shown as p (p.chemin)}
        <li class:off={!picked[p.chemin]}>
          <input type="checkbox" disabled={!p.mbid_recording} bind:checked={picked[p.chemin]} aria-label={t("tags.apply")} />
          <div class="t">
            {#if p.mbid_recording}
              <span class="ellipsis new"><bdi>{p.nouveau_artiste} — {p.nouveau_titre}</bdi></span>
              <span class="ellipsis sub" dir="auto">{p.nouvel_album}{p.nouvelle_annee ? ` · ${p.nouvelle_annee}` : ""}{p.type_sortie ? ` · ${p.type_sortie}` : ""}</span>
            {:else}
              <span class="ellipsis new">{t("tags.noMatch")}</span>
            {/if}
            <span class="ellipsis old">{t("tags.before", { old: "" })}<bdi>{p.ancien_artiste || "?"} — {p.ancien_titre || p.chemin}</bdi></span>
          </div>
          <span class="badge {p.statut}">{label(p.statut)}{p.mbid_recording ? ` · ${p.confiance}` : ""}</span>
        </li>
      {/each}
    </ul>
  </section>
  <div class="cta">
    <button class="pill-btn primary big" disabled={!nPicked} onclick={applyNow}>
      <Wand2 size={18} /> {tn("tags.applyBtn", nPicked)}
    </button>
  </div>
{/if}

<style>
  .intro, .work { border-radius: var(--radius-lg); padding: 14px 16px; display: grid; gap: 12px; }
  .row { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .ic, .done-ic { width: 38px; height: 38px; border-radius: 50%; display: grid; place-items: center; background: var(--mint-soft); color: var(--mint); flex-shrink: 0; }
  .done-ic.warn { background: rgba(255, 180, 60, .16); color: #ffb43c; }
  .txt { display: flex; flex-direction: column; gap: 2px; min-width: 0; flex: 1; }
  .opt { display: flex; gap: 10px; align-items: center; }
  .path { flex: 1; min-width: 0; display: flex; align-items: center; gap: 9px; padding: 7px 8px 7px 12px; border-radius: 12px; background: rgba(0,0,0,.22); color: var(--text-2); text-align: start; }
  .path span.ellipsis { flex: 1; min-width: 0; color: var(--text); font-size: 13px; }
  .path .change { font-size: 12px; font-weight: 600; padding: 4px 10px; border-radius: 999px; background: rgba(255,255,255,.12); color: var(--text); }
  .note { display: flex; align-items: center; gap: 6px; margin: 0; font-size: 12px; }
  .error { display: flex; align-items: center; gap: 8px; color: #ff8a9e; margin: 0; font-size: 13px; }
  .info { margin: 0; font-size: 12px; }
  .grow { flex: 1; }
  .cur { margin: 0; font-size: 12px; }
  .bar { height: 6px; border-radius: 6px; background: rgba(255,255,255,.1); overflow: hidden; }
  .bar span { display: block; height: 100%; background: linear-gradient(90deg, var(--mint), #7cf0c0); transition: width .3s var(--ease); }
  .fails { margin: 0; padding-inline-start: 18px; max-height: 120px; overflow: auto; font-size: 12px; }

  .list { flex: 1; min-height: 140px; border-radius: var(--radius-lg); display: flex; flex-direction: column; overflow: hidden; }
  .head { display: flex; align-items: center; gap: 8px; padding: 10px 12px; border-bottom: 1px solid var(--stroke-soft); flex-wrap: wrap; }
  .chips { display: inline-flex; background: rgba(0,0,0,.22); border-radius: 999px; padding: 3px; gap: 2px; }
  .chips button { padding: 5px 12px; border-radius: 999px; font-size: 12.5px; font-weight: 600; color: var(--text-2); }
  .chips button b { font-weight: 500; opacity: .7; margin-inline-start: 3px; }
  .chips button.on { background: rgba(255,255,255,.16); color: var(--text); }
  .mini-btn { display: inline-flex; align-items: center; gap: 6px; font-size: 12.5px; font-weight: 600; padding: 6px 11px; border-radius: 999px; background: rgba(255,255,255,.1); }
  .mini-btn:hover { background: rgba(255,255,255,.18); }
  .all { display: flex; align-items: center; gap: 9px; padding: 8px 16px 2px; font-size: 12.5px; }
  ul { list-style: none; margin: 0; padding: 6px; overflow-y: auto; flex: 1; }
  li { display: flex; align-items: center; gap: 12px; padding: 7px 10px; border-radius: 12px; content-visibility: auto; contain-intrinsic-size: auto 62px; }
  li:hover { background: var(--glass-hover); }
  li.off .t { opacity: .5; }
  input[type="checkbox"] { width: 16px; height: 16px; accent-color: var(--accent); flex-shrink: 0; margin: 0; }
  .t { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
  .new { font-size: 13.5px; font-weight: 600; }
  .t .sub { font-size: 12px; }
  .old { font-size: 11.5px; color: var(--text-3); }
  .badge { font-size: 11px; font-weight: 700; padding: 4px 9px; border-radius: 999px; flex-shrink: 0; }
  .badge.sur { background: var(--mint-soft); color: var(--mint); }
  .badge.a_verifier { background: rgba(255,180,60,.16); color: #ffb43c; }
  .badge.non_trouve { background: rgba(255,255,255,.08); color: var(--text-3); }
  .cta { display: flex; justify-content: center; }
  .pill-btn.big { height: 46px; padding: 0 26px; font-size: 15px; box-shadow: 0 14px 30px -10px rgba(255, 77, 109, .6); }
</style>
