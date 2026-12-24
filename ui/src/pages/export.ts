import { isIncomplete } from '../coverage';
import type { Notice, ValidationResult } from '../types';
import { SEVERITY_TR, RULE_CLASS_TR, t, tMsg, tRemediation, getLocale, intlLocale } from '../i18n';
import { augmentRouteLabels } from './fix';
import { getState } from '../state';
import { getLastEngineMode } from '../validator-client';
import { getLogs, getActions } from '../debug-buffer';
import { buildGoldenSnapshot } from '../golden';
import { buildExecutiveReportHtml, buildExecutiveReportModel } from '../executive-report';
import type { Locale } from '../i18n';
import { withAutoPrint, withLang } from '../print-doc';
import { escHtml } from '../escape';
import { csvCell } from '../csv';
import { formatBytes } from '../format';

// Bytes → human-readable size (with a locale decimal separator). Used for estimated export size.
const byteLen = (s: string): number => new TextEncoder().encode(s).length;

// Locale-aware number formatting (thousands separator tr "2.935.811" / en "2,935,811" /
// ja "2,935,811" / fr "2 935 811"). `undefined` used the BROWSER locale;
// formatting was wrong when the application language differed from the browser.
const fmtInt = (n: number): string => new Intl.NumberFormat(intlLocale()).format(n);
const fmtDec1 = (n: number): string => new Intl.NumberFormat(intlLocale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(n);

// Row icon inside a colored circle (currentColor). For card/stat headings.
const ICON: Record<string, string> = {
  doc:   '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/><path d="M8 13h8M8 17h8"/></svg>',
  chart: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3v18h18"/><rect x="7" y="11" width="3" height="6"/><rect x="12" y="7" width="3" height="10"/><rect x="17" y="13" width="3" height="4"/></svg>',
  shield:'<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>',
  csv:   '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/><path d="M8 13h2M8 17h2M14 13h2M14 17h2"/></svg>',
  braces:'<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3H7a2 2 0 0 0-2 2v4a2 2 0 0 1-2 2 2 2 0 0 1 2 2v4a2 2 0 0 0 2 2h1"/><path d="M16 3h1a2 2 0 0 1 2 2v4a2 2 0 0 0 2 2 2 2 0 0 0-2 2v4a2 2 0 0 1-2 2h-1"/></svg>',
  print: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 9V2h12v7"/><path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2"/><rect x="6" y="14" width="12" height="8"/></svg>',
};

interface SummaryData {
  file: string; ts: string; ruleTypes: number; pubScore: number; incomplete: boolean; overallScore: number;
  // disp = displayed (capped at 500 per rule); real = actual (corrected by capped_totals).
  disp: { total: number; critical: number; high: number; medium: number; low: number; info: number };
  real: { total: number; critical: number; high: number; medium: number; low: number; info: number };
  capped: boolean;  // did any rule hit the cap (real > disp)
  ruleCounts: Array<[string, number]>;  // [rule_id, actual count] — #21 diff unit
}

// Summary snapshot. Notices are capped at 500 per rule (WASM PER_RULE_CAP); actual totals
// come from result.capped_totals → provide both capped and actual columns.
function buildSummaryData(result: ValidationResult, fileName: string, ts: string): SummaryData {
  const sevDisp: Record<string, number> = {};
  const rcDisp: Record<string, number> = {};
  const ruleSev: Record<string, string> = {};
  for (const n of result.notices) {
    sevDisp[n.severity] = (sevDisp[n.severity] ?? 0) + 1;
    rcDisp[n.rule_id] = (rcDisp[n.rule_id] ?? 0) + 1;
    ruleSev[n.rule_id] = n.severity;
  }
  const cap = result.capped_totals ?? {};
  const sevReal: Record<string, number> = {};
  const rcReal: Record<string, number> = {};
  for (const rid of Object.keys(rcDisp)) {
    const real = cap[rid] ?? rcDisp[rid];
    rcReal[rid] = real;
    sevReal[ruleSev[rid]] = (sevReal[ruleSev[rid]] ?? 0) + real;
  }
  const g = (o: Record<string, number>, k: string) => o[k] ?? 0;
  const dispTotal = result.notices.length;
  const realTotal = Object.values(rcReal).reduce((a, b) => a + b, 0);
  const { r5 } = result.reports;
  return {
    file: fileName, ts, ruleTypes: Object.keys(rcDisp).length,
    pubScore: r5.pub_score, overallScore: r5.score, incomplete: isIncomplete(result),
    disp: { total: dispTotal, critical: g(sevDisp, 'CRITICAL'), high: g(sevDisp, 'HIGH'), medium: g(sevDisp, 'MEDIUM'), low: g(sevDisp, 'LOW'), info: g(sevDisp, 'INFO') },
    real: { total: realTotal, critical: g(sevReal, 'CRITICAL'), high: g(sevReal, 'HIGH'), medium: g(sevReal, 'MEDIUM'), low: g(sevReal, 'LOW'), info: g(sevReal, 'INFO') },
    capped: realTotal > dispTotal,
    ruleCounts: Object.entries(rcReal).sort((a, b) => b[1] - a[1]),
  };
}

// Diagnostic bundle (#14): whitelist fields ONLY. Feed content (stop names/coordinates,
// notice messages) is NEVER included — only metadata + aggregate counts.
function buildDebugBundle(result: ValidationResult, fileName: string, fileSize: number, ts: string): string {
  const s = buildSummaryData(result, fileName, ts);
  const nav = navigator as Navigator & { hardwareConcurrency?: number };
  const bundle = {
    schema: 'gtfs-analyzer-debug/1',
    generated_at: ts,
    app: {
      version: typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : 'dev',
      wasm_mode: getLastEngineMode() ?? 'unknown',
      user_agent: navigator.userAgent,
      language: getLocale(),
      hardware_concurrency: nav.hardwareConcurrency ?? null,
    },
    feed: { file_name: fileName, size_bytes: fileSize },
    config_delta: getState().configDelta || null,
    result_summary: {
      coverage_complete: !s.incomplete,
      scores: {
        score: s.overallScore, pub_score: s.pubScore,
        spec: result.reports.r5.spec_score, interop: result.reports.r5.interop_score,
        quality: result.reports.r5.quality_score, analytics: result.reports.r5.analytics_score,
      },
      rule_types: s.ruleTypes,
      notice_total_capped: s.disp.total,
      notice_total_actual: s.real.total,
      by_severity_actual: { critical: s.real.critical, high: s.real.high, medium: s.real.medium, low: s.real.low, info: s.real.info },
      rule_counts_actual: Object.fromEntries(s.ruleCounts),
      capped_rules: Object.keys(result.capped_totals ?? {}),
    },
    actions: getActions(),
    logs: getLogs(),
  };
  return JSON.stringify(bundle, null, 2);
}

// Severity rows: [label, disp, real, color]
function summaryRows(d: SummaryData): Array<[string, number, number, string | undefined]> {
  return [
    [t('export.html.total'), d.disp.total, d.real.total, undefined],
    [SEVERITY_TR['CRITICAL'], d.disp.critical, d.real.critical, '#dc2626'],
    [SEVERITY_TR['HIGH'], d.disp.high, d.real.high, '#ea580c'],
    [SEVERITY_TR['MEDIUM'], d.disp.medium, d.real.medium, '#ca8a04'],
    [SEVERITY_TR['LOW'], d.disp.low, d.real.low, '#16a34a'],
    [SEVERITY_TR['INFO'], d.disp.info, d.real.info, '#2563eb'],
  ];
}

// Copyable Markdown: metadata + capped/actual two-column count table + rule-count JSON for #21.
function summaryMarkdown(d: SummaryData): string {
  const meta = [
    `**${d.file} — ${t('export.summary.title')}**`,
    `${d.ts} · ${t('export.html.pub_score')} ${fmtDec1(d.pubScore)} / ${t('export.html.overall_score')} ${fmtDec1(d.overallScore)} · ${fmtInt(d.ruleTypes)} ${t('export.summary.rule_types')}`,
    ...(d.incomplete ? [`⚠️ **${t('domain.r1_incomplete_title')}.** ${t('domain.score_incomplete_warn')}`] : []),
  ].join('  \n');
  const head = `| ${t('export.summary.metric')} | ${t('export.summary.capped')} | ${t('export.summary.real')} |\n|---|--:|--:|`;
  const body = summaryRows(d).map(([k, disp, real]) => `| ${k} | ${fmtInt(disp)} | ${fmtInt(real)} |`).join('\n');
  const ruleJson = JSON.stringify({ file: d.file, ts: d.ts, scores: { pub: d.pubScore, overall: d.overallScore }, rule_counts: Object.fromEntries(d.ruleCounts) });
  return `${meta}\n\n${head}\n${body}\n\n<!-- rule_counts: actual totals (#21 diff) -->\n\`\`\`json\n${ruleJson}\n\`\`\`\n`;
}

// PNG rendering of the summary (the user reads it in the card). Capped / Actual two columns.
function summaryPng(d: SummaryData): string {
  const rows = summaryRows(d);
  const dpr = window.devicePixelRatio || 1;
  const W = 520, rowH = 30, top = d.incomplete ? 90 : 70, bot = 16;
  const H = top + (rows.length + 1) * rowH + bot;  // +1 header row
  const cv = document.createElement('canvas');
  cv.width = W * dpr; cv.height = H * dpr;
  const x = cv.getContext('2d')!;
  x.scale(dpr, dpr);
  x.fillStyle = '#ffffff'; x.fillRect(0, 0, W, H);
  const colCap = W - 150, colReal = W - 22;  // right-aligned column x positions
  // Heading: "<feed.zip> — Summary Table"
  const suffix = ` — ${t('export.summary.title')}`;
  x.font = '700 15px system-ui, sans-serif'; x.textAlign = 'left';
  let f = d.file;
  while (f.length > 4 && x.measureText(f + suffix).width > W - 36) f = f.slice(0, -1);
  if (f.length < d.file.length) f = f.slice(0, -1) + '…';
  x.fillStyle = '#1e293b'; x.fillText(f + suffix, 18, 28);
  // Metadata row
  x.fillStyle = '#64748b'; x.font = '12px system-ui, sans-serif';
  x.fillText(`${d.ts} · ${t('export.html.pub_score')} ${fmtDec1(d.pubScore)} · ${t('export.html.overall_score')} ${fmtDec1(d.overallScore)} · ${fmtInt(d.ruleTypes)} ${t('export.summary.rule_types')}`, 18, 48);
  if (d.incomplete) {
    x.fillStyle = '#b45309'; x.font = '700 12px system-ui, sans-serif';
    x.fillText(`⚠ ${t('domain.r1_incomplete_title')}`, 18, 67);
  }
  // Column headings
  let y = top;
  x.fillStyle = '#94a3b8'; x.font = '600 11px system-ui, sans-serif';
  x.textAlign = 'right'; x.fillText(t('export.summary.capped').toUpperCase(), colCap, y); x.fillText(t('export.summary.real').toUpperCase(), colReal, y);
  y += rowH;
  for (const [label, disp, real, color] of rows) {
    x.strokeStyle = '#eef2f7'; x.beginPath(); x.moveTo(18, y - 19); x.lineTo(W - 18, y - 19); x.stroke();
    x.fillStyle = '#475569'; x.font = '13px system-ui, sans-serif'; x.textAlign = 'left';
    x.fillText(label, 22, y);
    x.font = '700 13px system-ui, sans-serif'; x.textAlign = 'right';
    x.fillStyle = '#94a3b8'; x.fillText(fmtInt(disp), colCap, y);
    x.fillStyle = color ?? '#1e293b'; x.fillText(fmtInt(real), colReal, y);
    y += rowH;
  }
  return cv.toDataURL('image/png');
}

export function renderExport(
  root: HTMLElement,
  result: ValidationResult,
  fileName: string,
): void {
  // EN/JA parity: fill {route_label} in route-scoped finding messages (same as R2).
  augmentRouteLabels(result.notices, result.name_index);

  // Date-time stamp: written to every output for comparison (#21).
  const now = new Date().toISOString().slice(0, 19).replace('T', ' ');
  const fnTs = now.replace(/[: ]/g, '-');

  // Export contents are generated ON DEMAND, not on page load.
  //
  // Previously all nine were built here and kept alive in click-handler closures. In VBB Berlin,
  // indented JSON alone is 40 MB; a tab that validated the feed already holds ~2.6 GB of analysis
  // state, so keeping content that may never be downloaded is expensive. Each item is now built
  // when needed and released when done → at most ONE is resident at a time.
  const appVersion = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : 'dev';
  const engineMode = getLastEngineMode() ?? 'unknown';
  const generatedAt = getState().generatedAt ?? new Date();

  const makeHtml = () => buildReportHtml(result, fileName, now);
  const makeCsv  = () => buildCsv(result);
  const makeJson = () => JSON.stringify(result, null, 2);
  const makeDebug = () => buildDebugBundle(result, fileName, getState().fileSize, now);
  // The downloaded golden is used as a git-tracked regression baseline → deterministic
  // (per-second generated_at is omitted; validate_date remains day-granular). #42
  const makeGolden = () => buildGoldenSnapshot(result, fileName, generatedAt, getState().configDelta, getLastEngineMode() ?? 'unknown', { deterministic: true });
  const makeExecutive = (locale: Locale) => buildExecutiveReportHtml(buildExecutiveReportModel({
    result, fileName, generatedAt: now, locale, appVersion, engineMode,
  }));

  // For the size label, build-measure-DROP: the measured string is not kept in a closure and is
  // rebuilt on click. Rebuilding costs less than keeping 40 MB alive for the whole page lifetime.
  const sizeLabel = (build: () => string): string => formatBytes(byteLen(build()));

  const summary = buildSummaryData(result, fileName, now);
  const summaryImg = summaryPng(summary); // SHOWN as <img src> → must remain eager

  const { r5 } = result.reports;
  const fmtScore = (n: number) => new Intl.NumberFormat(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(n);
  const total = new Intl.NumberFormat(undefined).format(result.notices.length);

  const card = (id: string, icon: string, cls: string, title: string, badge: string, desc: string, btn: string, primary: boolean, size: string) => `
    <div class="exp-card${primary ? ' exp-card-rec' : ''}">
      <div class="exp-card-head">
        <span class="exp-card-icon exp-icon-${cls}">${icon}</span>
        <span class="exp-card-title">${title}</span>
        ${badge ? `<span class="exp-rec-badge">${badge}</span>` : ''}
      </div>
      <p class="exp-card-desc">${desc}</p>
      <button id="${id}" class="btn ${primary ? 'btn-primary' : 'btn-secondary'} exp-card-btn">${btn}</button>
      <p class="exp-card-size"><span class="exp-i">ⓘ</span> ${t('export.est_size')} <strong>${size}</strong></p>
    </div>`;

  root.innerHTML = `
    <section class="export-page">
      <div class="card">
        <h2 class="exp-title">${t('export.title')}</h2>
        <p class="exp-source">${t('export.source')} <code>${escHtml(fileName)}</code></p>

        ${isIncomplete(result) ? `<div class="rpt-score-warn"><strong>${t('domain.r1_incomplete_title')}.</strong> ${t('domain.score_incomplete_warn')}</div>` : ''}
        <div class="exp-stats">
          <div class="exp-stat">
            <span class="exp-stat-icon exp-icon-doc">${ICON.doc}</span>
            <span class="exp-stat-text"><span class="exp-stat-label">${t('export.html.total')}</span><span class="exp-stat-value">${total}</span></span>
          </div>
          <div class="exp-stat">
            <span class="exp-stat-icon exp-icon-green">${ICON.chart}</span>
            <span class="exp-stat-text"><span class="exp-stat-label">${t('export.html.pub_score')}</span><span class="exp-stat-value exp-val-pub">${fmtScore(r5.pub_score)}</span></span>
          </div>
          <div class="exp-stat">
            <span class="exp-stat-icon exp-icon-amber">${ICON.shield}</span>
            <span class="exp-stat-text"><span class="exp-stat-label">${t('export.html.overall_score')}</span><span class="exp-stat-value exp-val-qual">${fmtScore(r5.score)}</span></span>
          </div>
        </div>

        <h3 class="exp-formats-title">${t('export.formats.title')}</h3>
        <p class="exp-formats-sub">${t('export.formats.subtitle')}</p>

        <div class="exp-grid">
          <div class="exp-card exp-card-rec">
            <div class="exp-card-head">
              <span class="exp-card-icon exp-icon-pdf">${ICON.print}</span>
              <span class="exp-card-title">${t('export.card.executive.title')}</span>
              <span class="exp-rec-badge">${t('export.recommended')}</span>
            </div>
            <p class="exp-card-desc">${t('export.card.executive.desc')}</p>
            <label class="exp-report-language" for="executive-report-locale">${t('export.card.executive.language')}
              <select id="executive-report-locale">
                <option value="tr"${getLocale() === 'tr' ? ' selected' : ''}>Türkçe</option>
                <option value="en"${getLocale() === 'en' ? ' selected' : ''}>English</option>
                <option value="ja"${getLocale() === 'ja' ? ' selected' : ''}>日本語</option>
                <option value="fr"${getLocale() === 'fr' ? ' selected' : ''}>Français</option>
              </select>
            </label>
            <button id="btn-export-executive" class="btn btn-primary exp-card-btn">${t('export.card.executive.action')}</button>
            <p class="exp-card-size"><span class="exp-i">ⓘ</span> ${t('export.est_size')} <strong>${sizeLabel(() => makeExecutive(getLocale()))}</strong></p>
          </div>
          ${card('btn-export-html', ICON.doc,   'doc', t('export.card.html.title'), '', t('export.card.html.desc'), t('export.download'), false, sizeLabel(makeHtml))}
          ${card('btn-export-csv',  ICON.csv,   'csv', t('export.card.csv.title'),  '',                       t('export.card.csv.desc'),  t('export.download'), false, sizeLabel(makeCsv))}
          ${card('btn-export-json', ICON.braces,'json',t('export.card.json.title'), '',                       t('export.card.json.desc'), t('export.download'), false, sizeLabel(makeJson))}
          ${card('btn-export-pdf',  ICON.print, 'pdf', t('export.card.pdf.title'),  '',                       t('export.card.pdf.desc'),  t('export.print'),    false, t('export.size.browser'))}
        </div>

        <div class="exp-summary-card">
          <div class="exp-summary-head">
            <span class="exp-card-icon exp-icon-doc">${ICON.chart}</span>
            <span class="exp-card-title">${t('export.summary.title')}</span>
            <button id="btn-summary-copy" class="btn btn-secondary exp-summary-copy">${t('export.summary.copy')}</button>
            <button id="btn-summary-png" class="btn btn-secondary exp-summary-copy">PNG</button>
          </div>
          <p class="exp-card-desc">${t('export.summary.desc')}</p>
          <img class="exp-summary-img" src="${summaryImg}" alt="${t('export.summary.title')}" />
        </div>

        <div class="exp-summary-card">
          <div class="exp-summary-head">
            <span class="exp-card-icon exp-icon-amber">${ICON.shield}</span>
            <span class="exp-card-title">${t('export.debug.title')}</span>
            <button id="btn-debug-json" class="btn btn-secondary exp-summary-copy">${t('export.download')}</button>
            <button id="btn-golden-json" class="btn btn-secondary exp-summary-copy">Golden JSON</button>
          </div>
          <p class="exp-card-desc">${t('export.debug.desc')}</p>
          <p class="exp-card-desc exp-debug-privacy"><span class="exp-i">ⓘ</span> ${t('export.debug.privacy')}</p>
        </div>

        <div class="exp-note"><span class="exp-i">ⓘ</span> <strong>${t('export.note.label')}</strong> ${t('export.note.text')}</div>
      </div>
    </section>`;

  const dl = (s: string, mime: string, ext: string) =>
    triggerDownload(new Blob([s], { type: mime }), fileName.replace(/\.zip$/i, `-report-${fnTs}.${ext}`));

  root.querySelector('#btn-export-html')!.addEventListener('click', () => dl(makeHtml(), 'text/html; charset=utf-8', 'html'));
  root.querySelector('#btn-export-executive')!.addEventListener('click', () => {
    const locale = root.querySelector<HTMLSelectElement>('#executive-report-locale')!.value as Locale;
    const model = buildExecutiveReportModel({ result, fileName, generatedAt: now, locale, appVersion, engineMode });
    printHtml(buildExecutiveReportHtml(model), locale, false);
  });
  root.querySelector('#btn-export-csv')!.addEventListener('click',  () => dl('﻿' + makeCsv(), 'text/csv; charset=utf-8', 'csv'));
  root.querySelector('#btn-export-json')!.addEventListener('click', () => dl(makeJson(), 'application/json', 'json'));
  root.querySelector('#btn-export-pdf')!.addEventListener('click', () => printHtml(buildReportHtml(
    result,
    fileName,
    now,
    result.notices.length <= PRINT_FULL_NOTICE_LIMIT ? undefined : PRINT_EXAMPLES_PER_RULE,
  )));
  root.querySelector('#btn-debug-json')!.addEventListener('click', () =>
    triggerDownload(new Blob([makeDebug()], { type: 'application/json' }), fileName.replace(/\.zip$/i, `-debug-${fnTs}.json`)));
  root.querySelector('#btn-golden-json')!.addEventListener('click', () => {
    // Download name: <feed name>_<download date>_<version>.json. The version appears both in
    // the filename (easy identification) and in JSON content (app_version).
    const date = generatedAt.toISOString().slice(0, 19).replace(/[:T]/g, '-');
    const ver = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : 'dev';
    triggerDownload(new Blob([makeGolden()], { type: 'application/json' }), fileName.replace(/\.zip$/i, `_${date}_${ver}.json`));
  });

  const copyBtn = root.querySelector<HTMLButtonElement>('#btn-summary-copy')!;
  copyBtn.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(summaryMarkdown(summary));
      const old = copyBtn.textContent;
      copyBtn.textContent = t('export.summary.copied');
      setTimeout(() => { copyBtn.textContent = old; }, 1500);
    } catch { alert(t('export.summary.copy_failed')); }
  });
  root.querySelector('#btn-summary-png')!.addEventListener('click', () => {
    const a = document.createElement('a');
    a.href = summaryImg;
    a.download = fileName.replace(/\.zip$/i, `-summary-${fnTs}.png`);
    a.click();
  });
}

// Builds CSV content (without BOM; BOM is added during download).
function buildCsv(result: ValidationResult): string {
  const header = [
    t('export.csv.rule'), t('export.csv.severity'), t('export.csv.class'),
    t('export.csv.message'), t('export.csv.entity_id'), t('export.csv.file'), t('export.csv.service'), t('export.csv.row'),
  ];
  const rows = result.notices.map(n => [
    n.rule_id,
    SEVERITY_TR[n.severity] ?? n.severity,
    RULE_CLASS_TR[n.rule_class] ?? n.rule_class,
    tMsg(n),
    n.entity_id ?? '',
    n.file ?? '',
    n.service_id ?? '',
    n.line != null ? String(n.line) : '',
  ].map(csvCell).join(','));

  return [header.map(csvCell).join(','), ...rows].join('\r\n');
}

/// Number of sample findings shown per rule on the print path.
///
/// Downloaded HTML lists every finding — the browser lays it out only on screen. Printing is
/// a DIFFERENT task: split the document into A4 pages and rasterize each page. In VBB Berlin,
/// the table had 22,904 rows (~206,000 DOM nodes) and crashed AFTER the report tab rendered,
/// while the print preview was being generated.
///
/// A flat row cap did NOT SOLVE this: in the same feed, the first 2,000 rows by severity
/// represented only 8 of 96 rules because all 500 critical findings came from one rule
/// (PTH_014). A per-severity quota covered only 15/96 and still made the document long.
/// Grouping by rule covers all 96/96 rules in ~238 rows — the same principle the engine already
/// applies in STM_014/DQ_016. Full lists remain in HTML/CSV/JSON outputs.
const PRINT_EXAMPLES_PER_RULE = 3;
const PRINT_FULL_NOTICE_LIMIT = 2000;

const SEVERITY_RANK: Record<string, number> = { CRITICAL: 0, HIGH: 1, MEDIUM: 2, LOW: 3, INFO: 4 };

export function buildReportHtml(result: ValidationResult, fileName: string, ts: string, examplesPerRule?: number): string {
  const { r1, r5 } = result.reports;
  const incomplete = isIncomplete(result);
  const publishLabel = incomplete ? t('domain.r1_incomplete_title') : r1.publishable
    ? t('export.html.publishable_ok')
    : t('export.html.publishable_blocked');

  const value = (v: string | number | null | undefined): string =>
    v == null || v === '' ? t('export.html.no_value') : String(v);
  const valueHtml = (v: string | number | null | undefined): string => escHtml(value(v));
  const ruleTitle = (n: Notice): string => {
    const translated = t(`rule.${n.rule_id}`);
    return translated === `rule.${n.rule_id}` ? (n.title || n.rule_id) : translated;
  };
  const mapHref = (n: Notice): string | null => {
    if (n.entity_type !== 'Stop' || !n.entity_id) return null;
    const coords = result.name_index.stop_coords[n.entity_id];
    if (!coords) return null;
    return `https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(`${coords[0]},${coords[1]}`)}`;
  };
  const detailEntries = (n: Notice): string => {
    const entries = Object.entries(n.details ?? {});
    if (!entries.length) return '';
    return `<div class="notice-details notice-wide"><h4>${t('export.html.th.details')}</h4><dl>${entries.map(([key, item]) =>
      `<div><dt>${escHtml(key)}</dt><dd><code>${escHtml(item)}</code></dd></div>`).join('')}</dl></div>`;
  };
  const noticeCard = (n: Notice): string => {
    const map = mapHref(n);
    return `
      <article class="notice-card">
        <header class="notice-head">
          <div>
            <p class="notice-kicker">${escHtml(n.rule_id)} · ${escHtml(SEVERITY_TR[n.severity])} · ${escHtml(RULE_CLASS_TR[n.rule_class])}</p>
            <h3>${escHtml(ruleTitle(n))}</h3>
          </div>
          <code class="notice-id">${escHtml(n.id)}</code>
        </header>
        <div class="notice-message"><strong>${t('export.html.th.message')}</strong><p>${escHtml(tMsg(n))}</p></div>
        <div class="notice-grid">
          <div><span>${t('export.html.th.file')}</span><code>${valueHtml(n.file)}</code></div>
          <div><span>${t('export.html.th.row')}</span><code>${n.line != null ? String(n.line) : t('export.html.no_value')}</code></div>
          <div><span>${t('export.html.th.entity_type')}</span><code>${valueHtml(n.entity_type)}</code></div>
          <div><span>${t('export.html.th.entity_id')}</span><code>${valueHtml(n.entity_id)}</code></div>
          <div><span>${t('export.html.th.field')}</span><code>${valueHtml(n.field)}</code></div>
          <div><span>${t('export.html.th.service')}</span><code>${valueHtml(n.service_id)}</code></div>
          <div><span>${t('export.html.th.scope')}</span><code>${valueHtml(n.scope_key)}</code></div>
          <div><span>${t('export.html.th.blocks')}</span><code>${n.blocks.length ? escHtml(n.blocks.join(', ')) : t('export.html.no_value')}</code></div>
          <div class="notice-wide"><span>${t('export.html.th.observed')}</span><code>${valueHtml(n.observed_value)}</code></div>
          <div class="notice-wide"><span>${t('export.html.th.expected')}</span><code>${valueHtml(n.expected_value)}</code></div>
          <div><span>${t('export.html.th.effort')}</span><code>${String(n.base_effort)}</code></div>
          ${map ? `<div><a class="map-link" href="${escHtml(map)}" target="_blank" rel="noopener">${t('export.html.map_link')}</a></div>` : ''}
        </div>
        ${detailEntries(n)}
        <div class="notice-remediation notice-wide"><h4>${t('export.html.th.remediation')}</h4><p>${escHtml(tRemediation(n) || t('export.html.no_value'))}</p></div>
      </article>`;
  };

  const byRule = new Map<string, Notice[]>();
  for (const n of result.notices) {
    const list = byRule.get(n.rule_id);
    if (list) list.push(n); else byRule.set(n.rule_id, [n]);
  }
  // Rule order: severity first, then rule ID → deterministic and readable.
  const groups = [...byRule.entries()].sort((a, b) =>
    (SEVERITY_RANK[a[1][0]!.severity] ?? 9) - (SEVERITY_RANK[b[1][0]!.severity] ?? 9)
    || a[0].localeCompare(b[0]));

  const noticeSections = groups.map(([ruleId, list]) => {
    const head = list[0]!;
    // Actual total takes precedence over the cap; the displayed list may be capped per rule.
    const total = result.capped_totals?.[ruleId] ?? list.length;
    const examples = examplesPerRule == null ? list : list.slice(0, examplesPerRule);
    const shown = total > examples.length
      ? `<span class="rule-more">${escHtml(t('export.html.rule_examples', { shown: fmtInt(examples.length) }))}</span>`
      : '';
    return `
      <section class="rule-section">
        <header class="rule-head"><div><p class="notice-kicker">${escHtml(ruleId)}</p><h2>${escHtml(ruleTitle(head))}</h2><p>${escHtml(SEVERITY_TR[head.severity])} · ${escHtml(RULE_CLASS_TR[head.rule_class])}</p></div><strong>${fmtInt(total)}<small>${t('export.html.th.findings')}</small></strong></header>
        <div class="rule-action"><strong>${t('export.html.th.remediation')}</strong><p>${escHtml(tRemediation(head) || t('export.html.no_value'))}</p></div>
        ${shown ? `<p class="rule-truncation">${shown}</p>` : ''}
        ${examples.map(noticeCard).join('')}
      </section>`;
  }).join('');

  const truncationNote = examplesPerRule != null
    ? `<p class="report-note">${escHtml(t('export.html.print_grouped', { examples: String(examplesPerRule), rules: fmtInt(groups.length), total: fmtInt(result.notices.length) }))}</p>`
    : '';

  const breakdown = t('export.html.breakdown', {
    spec    : r5.spec_score.toFixed(1),
    interop : r5.interop_score.toFixed(1),
    quality : r5.quality_score.toFixed(1),
    analytics: r5.analytics_score.toFixed(1),
  });

  return `<!DOCTYPE html>
<html lang="${getLocale()}">
<head>
  <meta charset="UTF-8"/>
  <title>${t('export.html.doc_title')} - ${escHtml(fileName)}</title>
  <style>
    body { font-family: system-ui, sans-serif; max-width: 1180px; margin: 0 auto; padding: 2rem; color: #1e293b; background: #f8fafc; }
    h1 { font-size: 1.5rem; margin-bottom: .5rem; }
    h2 { font-size: 1.1rem; margin: 0; }
    h3, h4, p { margin-top: 0; }
    .summary { display: flex; gap: 2rem; flex-wrap: wrap; margin: 1rem 0 1.5rem; padding: 1rem; border: 1px solid #e2e8f0; border-radius: .6rem; background: #fff; }
    .kpi { display: flex; flex-direction: column; }
    .kpi-value { font-size: 1.8rem; font-weight: 700; }
    .kpi-label { font-size: .8rem; color: #64748b; }
    .score-breakdown { margin-top: .3rem; font-size: .8rem; color: #64748b; }
    .report-note { margin: 1rem 0; padding: .75rem 1rem; border: 1px solid #bfdbfe; border-radius: .5rem; background: #eff6ff; color: #1e3a8a; font-size: .85rem; }
    .rule-section { margin: 1.25rem 0; padding: 1rem; border: 1px solid #dbe4ec; border-radius: .7rem; background: #fff; }
    .rule-head { display: flex; justify-content: space-between; gap: 1rem; align-items: flex-start; padding-bottom: .75rem; border-bottom: 1px solid #e2e8f0; }
    .rule-head h2 { margin: .15rem 0 .25rem; }
    .rule-head p { margin: 0; color: #64748b; font-size: .82rem; }
    .rule-head > strong { color: #0f4c64; font-size: 1.5rem; text-align: right; white-space: nowrap; }
    .rule-head > strong small { display: block; color: #64748b; font-size: .72rem; font-weight: 500; }
    .rule-action { margin: .8rem 0; padding: .65rem .8rem; border-left: 4px solid #0f766e; border-radius: .25rem; background: #f0fdfa; font-size: .85rem; }
    .rule-action strong { color: #115e59; }
    .rule-action p { margin: .25rem 0 0; }
    .rule-truncation { margin: .5rem 0; color: #92400e; font-size: .78rem; }
    .rule-more { color: #92400e; }
    .notice-card { margin: .8rem 0; padding: .85rem; border: 1px solid #e2e8f0; border-left: 4px solid #64748b; border-radius: .5rem; background: #fff; break-inside: avoid; }
    .notice-head { display: flex; justify-content: space-between; gap: 1rem; align-items: flex-start; }
    .notice-kicker { margin: 0 0 .2rem; color: #64748b; font-size: .72rem; font-weight: 700; letter-spacing: .04em; text-transform: uppercase; }
    .notice-head h3 { margin: 0; font-size: 1rem; }
    .notice-id { color: #64748b; font-size: .68rem; word-break: break-all; }
    .notice-message { margin: .7rem 0; padding: .6rem .75rem; border-radius: .35rem; background: #f8fafc; font-size: .85rem; }
    .notice-message p { margin: .2rem 0 0; white-space: pre-wrap; }
    .notice-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: .45rem .7rem; }
    .notice-grid > div { min-width: 0; padding: .45rem .55rem; border: 1px solid #edf2f7; border-radius: .3rem; background: #fbfdff; }
    .notice-grid span, .notice-details h4, .notice-remediation h4 { display: block; margin-bottom: .18rem; color: #64748b; font-size: .7rem; font-weight: 700; text-transform: uppercase; letter-spacing: .03em; }
    .notice-grid code, .notice-details code { display: block; overflow-wrap: anywhere; white-space: pre-wrap; font-size: .78rem; }
    .notice-wide { grid-column: 1 / -1; }
    .notice-details { margin-top: .55rem; padding: .6rem .75rem; border-radius: .35rem; background: #f8fafc; }
    .notice-details dl { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: .35rem .8rem; margin: 0; }
    .notice-details dl > div { min-width: 0; }
    .notice-details dt { color: #64748b; font-size: .72rem; }
    .notice-details dd { margin: 0; }
    .notice-remediation { margin-top: .55rem; padding: .65rem .75rem; border-radius: .35rem; background: #f0fdf4; color: #14532d; }
    .notice-remediation p { margin: 0; white-space: pre-wrap; font-size: .84rem; }
    .map-link { color: #0369a1; font-weight: 700; text-decoration: none; }
    .map-link:hover { text-decoration: underline; }
    @media print { body { max-width: none; padding: 1rem; background: #fff; } .rule-section { margin: .7rem 0; } }
    @media screen and (max-width: 720px) { .notice-grid, .notice-details dl { grid-template-columns: 1fr; } .notice-wide { grid-column: auto; } }
  </style>
</head>
<body>
  <h1>${t('export.html.h1')}</h1>
  <p style="color:#64748b;font-size:.9rem">${t('export.source')} ${escHtml(fileName)}</p>
  <p style="color:#64748b;font-size:.82rem">${t('export.summary.datetime')}: ${escHtml(ts)}</p>
  <div class="report-note">${t('export.html.detail_intro')}${result.metrics.gtfs_jp_profile ? ` · ${t('export.html.gtfs_jp_profile')}: ${escHtml(result.metrics.gtfs_jp_profile)}` : ''}</div>

  ${incomplete ? `<div class="report-note" style="border-left:4px solid #d97706;background:#fffbeb;color:#92400e">${t('domain.score_incomplete_warn')}</div>` : ''}

  <div class="summary">
    <div class="kpi">
      <span class="kpi-value">${publishLabel}</span>
      <span class="kpi-label">${t('export.html.publishability')}</span>
    </div>
    <div class="kpi">
      <span class="kpi-value">${r5.score.toFixed(1)}<span style="font-size:1rem;font-weight:400">/100</span></span>
      <span class="kpi-label">${t('export.html.overall_score')}</span>
      <span class="score-breakdown">${breakdown}</span>
    </div>
    <div class="kpi">
      <span class="kpi-value">${r5.pub_score.toFixed(1)}<span style="font-size:1rem;font-weight:400">/100</span></span>
      <span class="kpi-label">${t('export.html.pub_score')}</span>
    </div>
    <div class="kpi">
      <span class="kpi-value">${result.notices.length}</span>
      <span class="kpi-label">${t('export.html.total')}</span>
    </div>
  </div>

  <h2>${t('export.html.h2_findings')}</h2>
  ${truncationNote}
  <div class="finding-list">${noticeSections || `<p class="report-note">${t('export.html.no_findings')}</p>`}</div>

  <footer style="margin-top:2rem;padding-top:1rem;border-top:1px solid #e2e8f0;text-align:center;font-size:.78rem;color:#64748b">
    <a href="https://github.com/ttezer/gtfs-analyzer" style="color:#64748b">github.com/ttezer/gtfs-analyzer</a> · MIT License
  </footer>
</body>
</html>`;
}

// Opens the pre-generated report in the print window (PDF = browser print dialog).
/// Opens the generated report in a separate tab (PDF = the browser's print dialog).
///
/// The report is written to a Blob URL and the window opens with `noopener` — instead of opening
/// an same-origin popup with `document.write`. This matters because a same-origin popup shares
/// the rendering process with the page that opened it. After validating a feed such as VBB Berlin,
/// the process holds ~2.6 GB of analysis state (WASM memory is not returned, cache records stay
/// live); opening another document caused both to be dropped. `noopener` opens a new browser
/// context group → separate process, separate memory budget; the report tab can no longer take
/// the application along with it.
///
/// ⚠️ Cost: with `noopener`, `window.open` ALWAYS returns `null` by spec, so it is impossible to
/// tell whether a popup was blocked. The blocked warning was removed for this reason; the call
/// comes directly from a click handler, so blocking is not expected in practice.
function printHtml(html: string, locale = getLocale(), autoPrint = true): void {
  const doc = withLang(autoPrint ? withAutoPrint(html) : html, locale);
  const url = URL.createObjectURL(new Blob([doc], { type: 'text/html;charset=utf-8' }));
  window.open(url, '_blank', 'noopener');
  // Keep the URL alive until the tab loads the document; revoking early produces a blank page.
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

function triggerDownload(blob: Blob, name: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}
