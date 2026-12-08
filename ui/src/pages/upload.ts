import { setResult, getState, setConfigDelta, setPage } from '../state';
import { FATAL_CODE_TR, t, tFatal, getLocale, intlLocale } from '../i18n';
import type { FatalError, ValidationResult, FileInfo } from '../types';
import { renderApp } from '../main';
import { GTFSZIP_BLOB, validateFile } from '../validator-client';
import { MAX_INPUT_BYTES, type EngineMode } from '../wasm';
import { validateFeedUrl, urlFileName, isZipSignature } from './url-helpers';
import { parseRuleIdList } from './rule-list';
import { escHtml } from '../escape';

const STAGE_ORDER = ['K1', 'K2', 'K3', 'K4', 'K5', 'K6', 'K7'];
let activeEngine: EngineMode | null = null;

function engineBadge(): string {
  return activeEngine ? `<span class="engine-badge">${escHtml(t(`engine.${activeEngine}`))}</span>` : '';
}

const CONFIG_KEYS: Array<{ key: string; type: 'float' | 'int'; def: number; min: number; max: number }> = [
  { key: 'max_speed_bus_kmh',        type: 'float', def: 120,  min: 60,   max: 200  },
  { key: 'max_speed_tram_kmh',       type: 'float', def: 100,  min: 40,   max: 160  },
  { key: 'max_speed_metro_kmh',      type: 'float', def: 150,  min: 80,   max: 250  },
  { key: 'max_speed_rail_kmh',       type: 'float', def: 300,  min: 100,  max: 400  },
  { key: 'max_speed_ferry_kmh',      type: 'float', def: 80,   min: 20,   max: 150  },
  { key: 'max_speed_cablecar_kmh',   type: 'float', def: 30,   min: 10,   max: 60   },
  { key: 'min_transfer_time_sec',    type: 'int',   def: 180,  min: 30,   max: 1800 },
  { key: 'max_transfer_distance_m',  type: 'float', def: 500,  min: 50,   max: 2000 },
  { key: 'max_shape_jump_km',        type: 'float', def: 10,   min: 1,    max: 50   },
  { key: 'stop_too_close_m',         type: 'float', def: 5,    min: 1,    max: 20   },
  { key: 'stop_far_from_shape_m',    type: 'float', def: 100,  min: 20,   max: 500  },
  { key: 'stop_far_from_parent_m',   type: 'float', def: 100,  min: 10,   max: 1000 },
  { key: 'feed_expiry_warning_days', type: 'int',   def: 30,   min: 1,    max: 60   },
  { key: 'service_gap_days',         type: 'int',   def: 7,    min: 3,    max: 30   },
  { key: 'big_gap_days',             type: 'int',   def: 14,   min: 7,    max: 60   },
  { key: 'upcoming_service_days',    type: 'int',   def: 7,    min: 1,    max: 90   },
  { key: 'max_trip_duration_hours',  type: 'float', def: 24,   min: 8,    max: 72   },
  { key: 'min_trip_duration_sec',    type: 'int',   def: 60,   min: 10,   max: 300  },
  { key: 'max_headway_warning_min',  type: 'int',   def: 240,  min: 60,   max: 720  },
  { key: 'bunching_threshold_min',   type: 'int',   def: 2,    min: 1,    max: 10   },
  { key: 'service_day_start_hour',   type: 'int',   def: 3,    min: 0,    max: 6    },
  { key: 'max_calendar_future_years', type: 'int',  def: 3,    min: 1,    max: 50   },
];

const GTFS_JP_PROFILES = ['auto', 'v3', 'v4'] as const;
type ConfigValue = number | string | string[];
type ConfigOverrides = Record<string, ConfigValue>;

export function renderUpload(root: HTMLElement): void {
  const state = getState();
  const hasResult = state.result !== null;
  const btnLabel = hasResult ? t('upload.load_another') : t('upload.load');

  root.innerHTML = `
    <div class="up-grid">

      <div class="up-cell up-url-bar">
        <div class="up-url-row">
          <input type="url" id="url-input" class="up-url-input" placeholder="${escHtml(t('upload.url_placeholder'))}" aria-label="${escHtml(t('upload.url_aria'))}"/>
          <button id="url-btn" class="btn btn-secondary btn-sm">${escHtml(t('upload.url_load'))}</button>
        </div>
        <span class="up-url-hint">${escHtml(t('upload.url_hint'))}</span>
      </div>

      <div class="up-cell up-files">
        <div class="lp-section-title">${t('upload.files_section')}</div>
        <div id="file-rows" class="lp-rows">
          ${hasResult && state.result!.metrics.file_stats.length > 0
            ? renderFileStatRows(state.result!.metrics.file_stats)
            : `<div class="lp-placeholder">${t('upload.no_files')}</div>`}
        </div>
      </div>

      <div class="up-cell up-drop">
        <div id="drop-zone" class="drop-zone" role="button" tabindex="0" aria-label="${escHtml(t('upload.drop_aria'))}">
          <svg class="upload-icon-sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M3 16.5v2.25A2.25 2.25 0 005.25 21h13.5A2.25 2.25 0 0021 18.75V16.5m-13.5-9L12 3m0 0l4.5 4.5M12 3v13.5"/>
          </svg>
          <span class="drop-primary">${t('upload.drag')}</span>
          <label id="upload-btn-label" class="btn btn-primary btn-sm" for="file-input">${escHtml(btnLabel)}</label>
          <input type="file" id="file-input" accept=".zip" class="visually-hidden" aria-label="${escHtml(t('upload.file_input_aria'))}"/>
        </div>
        <div id="uploaded-name" class="uploaded-name${hasResult && state.fileName ? '' : ' hidden'}">
          ${hasResult && state.fileName ? `${t('upload.loaded_file')} <strong>${escHtml(state.fileName)}</strong> ${engineBadge()}` : ''}
        </div>
        <div id="upload-error" class="upload-status hidden"></div>
      </div>

      <div class="up-cell up-stages">
        <div class="lp-section-title">${t('upload.stages_section')}</div>
        <div id="stage-rows" class="lp-rows">
          ${STAGE_ORDER.map(s => `
            <div class="lp-stage-row ${hasResult ? 'done' : 'waiting'}" data-stage="${s}">
              <span class="lp-icon">${hasResult ? '✓' : '○'}</span>
              <span class="lp-label">${escHtml(t(`stage.${s}`))}</span>
              <span class="lp-status">${hasResult ? '' : '—'}</span>
            </div>`).join('')}
        </div>
      </div>

      <div class="up-cell up-score">
        <div id="score-panel" class="score-compact${hasResult ? '' : ' hidden'}">
          ${hasResult ? renderScoreCompact(state.result!) : ''}
        </div>
        <div id="report-duration" class="report-duration${hasResult && state.reportDurationMs != null ? '' : ' hidden'}">
          ${hasResult && state.reportDurationMs != null ? escHtml(t('upload.report_ready', { duration: formatReportDuration(state.reportDurationMs) })) : ''}
        </div>
        <button id="btn-report" class="btn btn-primary btn-report" ${hasResult ? '' : 'disabled'}>
          ${t('upload.show_report')}
        </button>
      </div>

    </div>

    <div class="settings-wrap">
      <button class="settings-toggle" id="settings-toggle" type="button">
        <span class="settings-arrow" id="settings-arrow">▶</span>
        ${t('upload.settings_title')}
        ${state.configDelta && state.configDelta !== '{}'
          ? `<span class="settings-badge">${t('upload.settings_modified')}</span>` : ''}
      </button>
      <div class="settings-body hidden" id="settings-body">
        <div class="settings-grid" id="settings-grid">
          ${renderSettingsFields(parseConfigDelta(state.configDelta))}
        </div>
        <div class="settings-actions">
          <button id="btn-apply-settings" class="btn btn-primary btn-sm">${t('upload.apply')}</button>
          <button id="btn-reset-settings" class="btn btn-ghost btn-sm">${t('upload.reset')}</button>
          <span id="settings-status" class="settings-status hidden"></span>
        </div>
      </div>
    </div>`;

  attachUploadListeners(root);
  consumeQueryUrl(root);
}

// ── File rows ─────────────────────────────────────────────────────────────────

function renderFileStatRows(files: FileInfo[]): string {
  return files.map(f => {
    const kb = Math.round(f.bytes / 1024);
    const unitKey = t(`file.${f.name}`) !== `file.${f.name}` ? `file.${f.name}` : 'upload.row_unit';
    const label = pluralUnit(t(unitKey), f.rows, unitKey);
    return `
      <div class="lp-file-row done">
        <span class="lp-icon">✓</span>
        <span class="lp-label">${escHtml(f.name)}</span>
        <span class="lp-status">${formatCount(f.rows)} ${label} · ${formatSize(kb)}</span>
      </div>`;
  }).join('');
}

// ── Compact score panel ───────────────────────────────────────────────────────

function renderScoreCompact(result: ValidationResult): string {
  const { r5 } = result.reports;
  const cats = [
    { labelKey: 'class.SPEC',      weight: '×40%', value: r5.spec_score,      color: '#2563eb', bg: '#eff6ff' },
    { labelKey: 'class.INTEROP',   weight: '×30%', value: r5.interop_score,   color: '#92400e', bg: '#fef3c7' },
    { labelKey: 'class.QUALITY',   weight: '×20%', value: r5.quality_score,   color: '#15803d', bg: '#f0fdf4' },
    { labelKey: 'class.ANALYTICS', weight: '×10%', value: r5.analytics_score, color: '#6d28d9', bg: '#f5f3ff' },
  ];
  const qualColor = r5.score     >= 80 ? '#15803d' : r5.score     >= 60 ? '#92400e' : '#dc2626';
  const pubColor  = r5.pub_score >= 80 ? '#15803d' : r5.pub_score >= 60 ? '#d97706' : '#dc2626';

  const chips = cats.map(c =>
    `<div class="sc-chip" style="background:${c.bg};color:${c.color}">
      <div class="sc-chip-left">
        <span class="sc-chip-label">${t(c.labelKey)}</span>
        <span class="sc-weight">${c.weight}</span>
      </div>
      <span class="sc-chip-val">${c.value.toFixed(1)}</span>
    </div>`
  ).join('');

  return `
    <div class="sc-dual-header">
      <div class="sc-dual-item">
        <span class="sc-title">${t('score.pub')}</span>
        <span class="sc-overall" style="color:${pubColor}">${r5.pub_score.toFixed(1)}<span class="sc-max">/100</span></span>
      </div>
      <div class="sc-dual-sep"></div>
      <div class="sc-dual-item">
        <span class="sc-title">${t('score.overall')}</span>
        <span class="sc-overall" style="color:${qualColor}">${r5.score.toFixed(1)}<span class="sc-max">/100</span></span>
      </div>
    </div>
    <div class="sc-chips">${chips}</div>`;
}

// ── Settings fields ───────────────────────────────────────────────────────────

function renderSettingsFields(overrides: ConfigOverrides): string {
  const selectedProfile = typeof overrides.gtfs_jp_profile === 'string'
    && GTFS_JP_PROFILES.includes(overrides.gtfs_jp_profile as typeof GTFS_JP_PROFILES[number])
    ? overrides.gtfs_jp_profile
    : 'auto';
  const profileOverridden = selectedProfile !== 'auto';
  const profileOptions = GTFS_JP_PROFILES.map(profile =>
    `<option value="${profile}" ${selectedProfile === profile ? 'selected' : ''}>${escHtml(t(`cfg.gtfs_jp_profile.${profile}`))}</option>`
  ).join('');
  const profileRow = `
      <div class="sf-row${profileOverridden ? ' sf-overridden' : ''}">
        <label class="sf-label" title="${escHtml(t('cfg.gtfs_jp_profile.desc'))}">${escHtml(t('cfg.gtfs_jp_profile.label'))}</label>
        <div class="sf-control">
          <select class="sf-select sf-value" data-key="gtfs_jp_profile" data-def="auto" aria-label="${escHtml(t('cfg.gtfs_jp_profile.label'))}">
            ${profileOptions}
          </select>
          <button class="sf-reset btn btn-ghost" data-key="gtfs_jp_profile" title="${t('upload.reset')}"
            ${!profileOverridden ? 'style="visibility:hidden"' : ''}>✕</button>
        </div>
        <div class="sf-desc">${escHtml(t('cfg.gtfs_jp_profile.desc'))} (${t('upload.default_for', { val: t('cfg.gtfs_jp_profile.auto') })})</div>
      </div>`;
  const disabled = Array.isArray(overrides.disabled_rule_ids) ? overrides.disabled_rule_ids : [];
  const disabledOverridden = disabled.length > 0;
  // Nishizawa feedback (2): allow unnecessary checks to be disabled for a local publication profile.
  // Spec rules and unknown IDs are rejected by the engine (check_rule_scope).
  const disabledRow = `
      <div class="sf-row${disabledOverridden ? ' sf-overridden' : ''}">
        <label class="sf-label" title="${escHtml(t('cfg.disabled_rule_ids.desc'))}">${escHtml(t('cfg.disabled_rule_ids.label'))}</label>
        <div class="sf-control">
          <input class="sf-input sf-value" type="text" data-key="disabled_rule_ids" data-def="" data-type="list"
            placeholder="DQ_003, DQ_004, TRP_021" value="${escHtml(disabled.join(', '))}"
            aria-label="${escHtml(t('cfg.disabled_rule_ids.label'))}"/>
          <button class="sf-reset btn btn-ghost" data-key="disabled_rule_ids" title="${t('upload.reset')}"
            ${!disabledOverridden ? 'style="visibility:hidden"' : ''}>✕</button>
        </div>
        <div class="sf-desc">${escHtml(t('cfg.disabled_rule_ids.desc'))}</div>
      </div>`;
  return profileRow + disabledRow + CONFIG_KEYS.map(f => {
    const val = overrides[f.key] !== undefined ? overrides[f.key] : f.def;
    const isOverridden = overrides[f.key] !== undefined;
    const label = t(`cfg.${f.key}.label`);
    const unit  = t(`cfg.${f.key}.unit`);
    const desc  = t(`cfg.${f.key}.desc`);
    return `
      <div class="sf-row${isOverridden ? ' sf-overridden' : ''}">
        <label class="sf-label" title="${escHtml(desc)}">${escHtml(label)}</label>
        <div class="sf-control">
          <input class="sf-input sf-value" type="number" data-key="${f.key}" data-def="${f.def}"
            data-type="${f.type}" min="${f.min}" max="${f.max}"
            step="${f.type === 'int' ? 1 : 0.1}" value="${val}"/>
          <span class="sf-unit">${unit}</span>
          <button class="sf-reset btn btn-ghost" data-key="${f.key}" title="${t('upload.reset')}"
            ${!isOverridden ? 'style="visibility:hidden"' : ''}>✕</button>
        </div>
        <div class="sf-desc">${escHtml(desc)} (${t('upload.default_for', { val: f.def })})</div>
      </div>`;
  }).join('');
}

function parseConfigDelta(delta: string): ConfigOverrides {
  if (!delta || delta === '{}') return {};
  try {
    const parsed: unknown = JSON.parse(delta);
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {};
    const result: ConfigOverrides = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof value === 'number' && isFinite(value)) result[key] = value;
      else if (typeof value === 'string') result[key] = value;
      else if (Array.isArray(value) && value.every(v => typeof v === 'string')) result[key] = value as string[];
    }
    return result;
  } catch { return {}; }
}

// ?url=<https zip>: auto-load a feed from the query string ONCE per page load
// (re-rendering the upload page must not re-download). Same guards as the URL box
// (https-only, no credentials, CORS fallback) because it goes through handleUrl.
// The download starts only after the user confirms.
let queryUrlConsumed = false;
function consumeQueryUrl(root: HTMLElement): void {
  if (queryUrlConsumed || typeof location === 'undefined') return;
  queryUrlConsumed = true;
  const v = new URLSearchParams(location.search).get('url')?.trim();
  if (!v) return;
  const input = root.querySelector<HTMLInputElement>('#url-input');
  if (input) input.value = v;
  const errorEl = root.querySelector<HTMLElement>('#upload-error');
  if (!errorEl) return;
  // A shared link must not start a (possibly large) download on its own: ask first.
  // On cancel the URL stays in the box, so "Load from URL" still works.
  confirmQueryUrl(v, () => { void handleUrl(v, root, errorEl); });
}

function confirmQueryUrl(url: string, onOk: () => void): void {
  const overlay = document.createElement('div');
  overlay.className = 'mm-overlay';
  overlay.innerHTML = `
    <div class="mm-box" role="dialog" aria-modal="true" aria-labelledby="url-confirm-title">
      <div class="mm-header"><span class="mm-title" id="url-confirm-title">${escHtml(t('upload.url_confirm_title'))}</span></div>
      <div class="pm-body">
        <p>${escHtml(t('upload.url_confirm_body'))}</p>
        <p><code style="word-break:break-all">${escHtml(url)}</code></p>
        <div style="display:flex;gap:.5rem;justify-content:flex-end;margin-top:1rem">
          <button type="button" class="btn btn-secondary btn-sm" data-act="cancel">${escHtml(t('upload.url_confirm_cancel'))}</button>
          <button type="button" class="btn btn-primary btn-sm" data-act="ok">${escHtml(t('upload.url_confirm_ok'))}</button>
        </div>
      </div>
    </div>`;
  const close = () => { overlay.remove(); document.removeEventListener('keydown', onKey); };
  const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') close(); };
  overlay.addEventListener('click', e => {
    const act = (e.target as HTMLElement).closest<HTMLElement>('[data-act]')?.dataset['act'];
    if (e.target === overlay || act === 'cancel') close();
    else if (act === 'ok') { close(); onOk(); }
  });
  document.addEventListener('keydown', onKey);
  document.body.appendChild(overlay);
  overlay.querySelector<HTMLButtonElement>('[data-act="ok"]')?.focus();
}

// ── Olay dinleyicileri ───────────────────────────────────────────────────────

function attachUploadListeners(root: HTMLElement): void {
  const dropZone  = root.querySelector<HTMLElement>('#drop-zone')!;
  const fileInput = root.querySelector<HTMLInputElement>('#file-input')!;
  const errorEl   = root.querySelector<HTMLElement>('#upload-error')!;

  fileInput.addEventListener('change', () => {
    const file = fileInput.files?.[0];
    if (file) void handleFile(file, root, errorEl);
  });

  dropZone.addEventListener('dragover', (e) => {
    e.preventDefault();
    if (!dropZone.classList.contains('loading')) dropZone.classList.add('drag-over');
  });
  dropZone.addEventListener('dragleave', () => dropZone.classList.remove('drag-over'));
  dropZone.addEventListener('drop', (e) => {
    e.preventDefault();
    dropZone.classList.remove('drag-over');
    if (dropZone.classList.contains('loading')) return;
    const file = e.dataTransfer?.files[0];
    if (file) void handleFile(file, root, errorEl);
  });
  dropZone.addEventListener('keydown', (e) => {
    if ((e.key === 'Enter' || e.key === ' ') && !dropZone.classList.contains('loading'))
      fileInput.click();
  });

  // #45: load from a URL (client-side fetch).
  const urlInput = root.querySelector<HTMLInputElement>('#url-input');
  const urlBtn   = root.querySelector<HTMLButtonElement>('#url-btn');
  const loadUrl = () => {
    if (dropZone.classList.contains('loading')) return;
    const v = urlInput?.value.trim() ?? '';
    if (v) void handleUrl(v, root, errorEl);
  };
  urlBtn?.addEventListener('click', loadUrl);
  urlInput?.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); loadUrl(); }
  });

  root.querySelector('#btn-report')?.addEventListener('click', () => { setPage('domain'); renderApp(); });

  const settingsToggle = root.querySelector<HTMLButtonElement>('#settings-toggle')!;
  const settingsBody   = root.querySelector<HTMLElement>('#settings-body')!;
  const settingsArrow  = root.querySelector<HTMLElement>('#settings-arrow')!;

  settingsToggle.addEventListener('click', () => {
    const isOpen = !settingsBody.classList.contains('hidden');
    settingsBody.classList.toggle('hidden', isOpen);
    settingsArrow.textContent = isOpen ? '▶' : '▼';
  });

  root.querySelector('#btn-apply-settings')?.addEventListener('click', () => applySettings(root));
  root.querySelector('#btn-reset-settings')?.addEventListener('click', () => resetSettings(root));

  root.querySelectorAll<HTMLButtonElement>('.sf-reset').forEach(btn => {
    btn.addEventListener('click', () => {
      const key = btn.dataset['key']!;
      const input = root.querySelector<HTMLInputElement>(`.sf-input[data-key="${CSS.escape(key)}"]`);
      if (input) {
        input.value = input.dataset['def']!;
        input.closest('.sf-row')?.classList.remove('sf-overridden');
        btn.style.visibility = 'hidden';
      }
    });
  });

  root.querySelectorAll<HTMLInputElement | HTMLSelectElement>('.sf-value').forEach(input => {
    input.addEventListener('change', () => {
      const btn = root.querySelector<HTMLButtonElement>(
        `.sf-reset[data-key="${CSS.escape(input.dataset['key']!)}"]`);
      if (btn) btn.style.visibility = 'visible';
      input.closest('.sf-row')?.classList.add('sf-overridden');
    });
  });
}

function applySettings(root: HTMLElement): void {
  saveSettings(root);

  const statusEl = root.querySelector<HTMLElement>('#settings-status')!;
  statusEl.textContent = t('upload.settings_saved');
  statusEl.className = 'settings-status ok';
  setTimeout(() => { statusEl.className = 'settings-status hidden'; }, 3000);
}

function saveSettings(root: HTMLElement): void {
  const delta: ConfigOverrides = {};
  root.querySelectorAll<HTMLInputElement | HTMLSelectElement>('.sf-value').forEach(input => {
    const key = input.dataset['key']!;
    const def = input.dataset['def']!;
    if (input instanceof HTMLSelectElement) {
      if (input.value !== def) delta[key] = input.value;
      return;
    }
    if (input.dataset['type'] === 'list') {
      const ids = parseRuleIdList(input.value);
      if (ids.length > 0) delta[key] = ids;
      return;
    }
    const numericDef = parseFloat(def);
    const val = input.dataset['type'] === 'int'
      ? parseInt(input.value, 10)
      : parseFloat(input.value);
    if (!isNaN(val) && val !== numericDef) delta[key] = val;
  });
  const deltaStr = Object.keys(delta).length > 0 ? JSON.stringify(delta) : '';
  setConfigDelta(deltaStr);
}

function resetSettings(root: HTMLElement): void {
  root.querySelectorAll<HTMLInputElement | HTMLSelectElement>('.sf-value').forEach(input => {
    input.value = input.dataset['def']!;
    input.closest('.sf-row')?.classList.remove('sf-overridden');
    const btn = root.querySelector<HTMLButtonElement>(
      `.sf-reset[data-key="${CSS.escape(input.dataset['key']!)}"]`);
    if (btn) btn.style.visibility = 'hidden';
  });
  setConfigDelta('');

  const statusEl = root.querySelector<HTMLElement>('#settings-status')!;
  statusEl.textContent = t('upload.settings_reset');
  statusEl.className = 'settings-status ok';
  setTimeout(() => { statusEl.className = 'settings-status hidden'; }, 3000);
}

// ── File processing ────────────────────────────────────────────────────────────

// Must match wasm.ts MAX_INPUT_BYTES and crates/wasm MAX_INPUT_BYTES;
// the number in the error message is derived from here (not hard-coded).
const MAX_FILE_BYTES = MAX_INPUT_BYTES;
const MAX_FILE_MB = MAX_FILE_BYTES / 1_048_576;
// A URL download is collected into one ArrayBuffer, which Chrome cannot build or transfer at
// 2 GiB or more; a dropped file is handed to the worker as a Blob and read in chunks instead.
const MAX_URL_BYTES = Math.min(MAX_FILE_BYTES, 2 ** 31 - 1);

async function handleFile(file: File, root: HTMLElement, errorEl: HTMLElement): Promise<void> {
  if (!file.name.endsWith('.zip')) {
    showError(errorEl, { code: 'InvalidInput', message: t('upload.error_zip') });
    return;
  }
  if (file.size > MAX_FILE_BYTES) {
    showError(errorEl, {
      code: 'InvalidInput',
      message: t('upload.error_size', { mb: (file.size / 1_048_576).toFixed(1), max: MAX_FILE_MB }),
    });
    return;
  }
  let buffer: ArrayBuffer | Blob;
  try { buffer = file.size < 2 ** 31 && !GTFSZIP_BLOB ? await file.arrayBuffer() : file; }
  catch (err) { showError(errorEl, err as FatalError); return; }
  await handleBuffer(buffer, file.name, file.size, root, errorEl);
}

// #45: download a feed CLIENT-SIDE from a URL. Works on CORS-enabled hosts (for example, Mobility Database);
// on a host without CORS, the browser blocks fetch → clear message + download-and-drop fallback.
// The core/WASM makes NO internet requests; downloading happens only in this UI layer.
async function handleUrl(rawUrl: string, root: HTMLElement, errorEl: HTMLElement): Promise<void> {
  if (!rawUrl.trim()) return;

  // 1) Cheap client-side validation (no network): https required, embedded credentials rejected.
  const check = validateFeedUrl(rawUrl);
  if (!check.ok) {
    const key = check.reason === 'https' ? 'upload.url_https'
      : check.reason === 'credentials' ? 'upload.url_credentials'
      : check.reason === 'private' ? 'upload.url_private' : 'upload.url_invalid';
    showError(errorEl, { code: 'InvalidInput', message: t(key) });
    return;
  }
  const url = check.url;
  const name = urlFileName(url);
  errorEl.className = 'upload-status hidden';
  // DOWNLOAD stage: do not touch the K1–K7 rows, file list, or score panel.
  // The real setLoading() runs in handleBuffer after the ZIP is downloaded and its signature is verified.
  // If downloading fails, clearLoading rolls back this lightweight state → the previous result is preserved.
  setUrlDownloading(root, name);

  // 2) Header fetch — CORS/DNS/TLS/offline cannot be distinguished here; all become TypeError.
  let resp: Response;
  try {
    resp = await fetch(url.href, {
      credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'follow',
      signal: AbortSignal.timeout(30_000),
    });
  } catch (err) {
    clearLoading(root);
    if (err instanceof DOMException && err.name === 'TimeoutError') {
      showError(errorEl, { code: 'InvalidInput', message: t('upload.url_timeout') });
    } else {
      showUrlBlocked(errorEl, url); // shared CORS/network message + real clickable-link fallback
    }
    return;
  }
  // 2b) The request followed redirects: the FINAL address must pass the same checks as the
  // typed one (https, no credentials, not local/private) before any of its body is read.
  if (resp.redirected && !validateFeedUrl(resp.url).ok) {
    clearLoading(root);
    void resp.body?.cancel();
    showError(errorEl, { code: 'InvalidInput', message: t('upload.url_redirect_blocked') });
    return;
  }
  // 3) Read HTTP errors when CORS allows the response.
  if (!resp.ok) {
    clearLoading(root);
    showError(errorEl, { code: 'InvalidInput', message: t('upload.url_http', { status: String(resp.status) }) });
    return;
  }
  // 4) Early Content-Length rejection (optional, may be wrong → the real limit is enforced on the stream).
  const declared = Number(resp.headers.get('content-length'));
  if (declared && declared > MAX_FILE_BYTES) {
    clearLoading(root);
    showError(errorEl, { code: 'InvalidInput', message: t('upload.error_size', { mb: (declared / 1_048_576).toFixed(1), max: MAX_FILE_MB }) });
    return;
  }
  if (declared && declared > MAX_URL_BYTES) {
    clearLoading(root);
    void resp.body?.cancel();
    showUrlTooLarge(errorEl, url);
    return;
  }
  // 5) Capped stream download (actual byte count against Content-Length lies) + body-error stage.
  let buffer: ArrayBuffer;
  try { buffer = await readCapped(resp, MAX_URL_BYTES); }
  catch (err) {
    clearLoading(root);
    if (err instanceof RangeError) { showUrlTooLarge(errorEl, url); return; }
    showError(errorEl, { code: 'InvalidInput', message: t('upload.url_body') });
    return;
  }
  // 6) ZIP signature (PK\x03\x04) — authoritative content check instead of the extension.
  if (!isZipSignature(new Uint8Array(buffer, 0, Math.min(4, buffer.byteLength)))) {
    clearLoading(root);
    showError(errorEl, { code: 'InvalidInput', message: t('upload.url_not_zip') });
    return;
  }

  await handleBuffer(buffer, name, buffer.byteLength, root, errorEl);
}

// Read the response body as a stream with a byte limit; throw RangeError and stop downloading when exceeded.
async function readCapped(resp: Response, maxBytes: number): Promise<ArrayBuffer> {
  if (!resp.body) {
    const buf = await resp.arrayBuffer();
    if (buf.byteLength > maxBytes) throw new RangeError('exceeds limit');
    return buf;
  }
  const reader = resp.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > maxBytes) { await reader.cancel(); throw new RangeError('exceeds limit'); }
    chunks.push(value);
  }
  const out = new Uint8Array(total);
  let off = 0;
  for (const c of chunks) { out.set(c, off); off += c.byteLength; }
  return out.buffer;
}

// CORS/network error: the browser hides the reason → honest common message + real clickable link.
// Do NOT TRUST the cross-origin `download` attribute; a plain link lets the user download it.
function showUrlBlocked(el: HTMLElement, url: URL): void {
  el.className = 'upload-status error';
  el.innerHTML = `${escHtml(t('upload.url_blocked'))} `
    + `<a href="${escHtml(url.href)}" target="_blank" rel="noopener noreferrer">${escHtml(t('upload.url_open_link'))}</a> `
    + escHtml(t('upload.url_then_drop'));
}

// URL too large to load in the browser: offer the download link; the dropped file takes the Blob path.
function showUrlTooLarge(el: HTMLElement, url: URL): void {
  el.className = 'upload-status error';
  el.innerHTML = `${escHtml(t('upload.url_too_large'))} `
    + `<a href="${escHtml(url.href)}" target="_blank" rel="noopener noreferrer">${escHtml(t('upload.url_open_link'))}</a> `
    + escHtml(t('upload.url_then_drop'));
}

async function handleBuffer(buffer: ArrayBuffer | Blob, fileName: string, fileSize: number, root: HTMLElement, errorEl: HTMLElement): Promise<void> {
  errorEl.className = 'upload-status hidden';
  // Settings are edited in the form before the explicit Apply button is pressed.
  // Commit the current controls at upload time so selecting a profile and then
  // choosing a feed cannot silently run with the previous config delta.
  saveSettings(root);
  setLoading(root, fileName, fileSize);
  const startedAt = performance.now();

  try {
    const result = await validateFile(buffer, getState().configDelta, {
      onEngine: (mode) => {
        activeEngine = mode;
        const name = root.querySelector<HTMLElement>('#uploaded-name');
        if (name) {
          name.classList.remove('hidden');
          name.innerHTML = `<strong>${escHtml(fileName)}</strong> ${engineBadge()}`;
        }
      },
      onFileList: (files) => {
        const container = root.querySelector<HTMLElement>('#file-rows');
        if (!container) return;
        container.innerHTML = '';
        files.forEach(f => {
          const row = document.createElement('div');
          row.className = 'lp-file-row reading';
          row.dataset['file'] = f.name;
          const sizeKb = Math.round(f.uncompressed_size / 1024);
          const readingLabel = `${formatSize(sizeKb)} ${t('upload.running')}`;
          row.innerHTML = `
            <span class="lp-icon">○</span>
            <span class="lp-label">${escHtml(f.name)}</span>
            <span class="lp-status">${readingLabel}</span>`;
          container.appendChild(row);
        });
      },
      onFileDone: (name, rows, bytes) => {
        const container = root.querySelector<HTMLElement>('#file-rows');
        const row = container?.querySelector<HTMLElement>(`[data-file="${CSS.escape(name)}"]`);
        if (!row) return;
        row.className = 'lp-file-row done';
        row.querySelector('.lp-icon')!.textContent = '✓';
        const unitKey = t(`file.${name}`) !== `file.${name}` ? `file.${name}` : 'upload.row_unit';
        const label = pluralUnit(t(unitKey), rows, unitKey);
        row.querySelector<HTMLElement>('.lp-status')!.textContent =
          `${formatCount(rows)} ${label} · ${formatSize(Math.round(bytes / 1024))}`;
      },
      onStageDone: (stage, elapsed_ms) => {
        const stageEl = root.querySelector<HTMLElement>(`[data-stage="${CSS.escape(stage)}"]`);
        if (!stageEl) return;
        stageEl.className = 'lp-stage-row done';
        stageEl.querySelector('.lp-icon')!.textContent = '✓';
        stageEl.querySelector<HTMLElement>('.lp-status')!.textContent =
          elapsed_ms < 1000
            ? `${elapsed_ms} ${t('upload.unit_ms')}`
            : `${(elapsed_ms / 1000).toLocaleString(intlLocale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 })} ${t('upload.unit_sec')}`;
        const idx = STAGE_ORDER.indexOf(stage);
        if (idx >= 0 && idx < STAGE_ORDER.length - 1) {
          const nextEl = root.querySelector<HTMLElement>(
            `[data-stage="${CSS.escape(STAGE_ORDER[idx + 1])}"]`);
          if (nextEl?.classList.contains('waiting')) {
            nextEl.className = 'lp-stage-row running';
            nextEl.querySelector('.lp-icon')!.textContent = '⋯';
            nextEl.querySelector<HTMLElement>('.lp-status')!.textContent = t('upload.running');
          }
        }
      },
    });

    setResult(result, fileName, fileSize, performance.now() - startedAt);
    activateResult(root, result);
  } catch (err: unknown) {
    clearLoading(root);
    resetProgressRows(root);
    showError(errorEl, err as FatalError);
  }
}

// #45: URL download-stage indicator. Unlike setLoading, it does NOT REBUILD the stage rows (K1–K7),
// file list, or score panel → if downloading fails, clearLoading removes it and preserves any
// previous successful result on screen. It only locks the drop area and shows the
// "<file> downloading…" text. The dropZone.loading class guards against concurrency.
function setUrlDownloading(root: HTMLElement, fileName: string): void {
  const dropZone  = root.querySelector<HTMLElement>('#drop-zone')!;
  const fileInput = root.querySelector<HTMLInputElement>('#file-input')!;
  const btnLabel  = root.querySelector<HTMLElement>('#upload-btn-label')!;
  dropZone.classList.add('loading');
  fileInput.disabled = true;
  btnLabel.setAttribute('aria-disabled', 'true');
  btnLabel.style.opacity = '0.5';
  btnLabel.style.pointerEvents = 'none';
  const dropPrimary = dropZone.querySelector('.drop-primary');
  if (dropPrimary) dropPrimary.textContent = t('upload.url_downloading', { name: fileName });
}

function setLoading(root: HTMLElement, fileName: string, fileSize: number): void {
  const dropZone  = root.querySelector<HTMLElement>('#drop-zone')!;
  const fileInput = root.querySelector<HTMLInputElement>('#file-input')!;
  const btnLabel  = root.querySelector<HTMLElement>('#upload-btn-label')!;

  const scorePanel = root.querySelector<HTMLElement>('#score-panel');
  if (scorePanel) { scorePanel.classList.add('hidden'); scorePanel.innerHTML = ''; }
  const reportDuration = root.querySelector<HTMLElement>('#report-duration');
  if (reportDuration) { reportDuration.classList.add('hidden'); reportDuration.textContent = ''; }
  const btnReport = root.querySelector<HTMLButtonElement>('#btn-report');
  if (btnReport) btnReport.disabled = true;

  const uploadedName = root.querySelector<HTMLElement>('#uploaded-name');
  if (uploadedName) { uploadedName.classList.add('hidden'); uploadedName.innerHTML = ''; }

  dropZone.classList.add('loading');
  fileInput.disabled = true;
  btnLabel.setAttribute('aria-disabled', 'true');
  btnLabel.style.opacity = '0.5';
  btnLabel.style.pointerEvents = 'none';

  const sizeMb = (fileSize / 1_048_576).toFixed(1);
  const dropPrimary = dropZone.querySelector('.drop-primary');
  if (dropPrimary) dropPrimary.textContent = `${fileName} (${sizeMb} MB) ${t('upload.running')}`;

  const stageRows = root.querySelector<HTMLElement>('#stage-rows');
  if (stageRows) {
    stageRows.innerHTML = STAGE_ORDER.map((s, i) => `
      <div class="lp-stage-row ${i === 0 ? 'running' : 'waiting'}" data-stage="${s}">
        <span class="lp-icon">${i === 0 ? '⋯' : '○'}</span>
        <span class="lp-label">${escHtml(t(`stage.${s}`))}</span>
        <span class="lp-status">${i === 0 ? t('upload.running') : t('upload.waiting')}</span>
      </div>`).join('');
  }
}

function clearLoading(root: HTMLElement): void {
  const dropZone  = root.querySelector<HTMLElement>('#drop-zone')!;
  const fileInput = root.querySelector<HTMLInputElement>('#file-input')!;
  const btnLabel  = root.querySelector<HTMLElement>('#upload-btn-label')!;
  dropZone.classList.remove('loading');
  fileInput.disabled = false;
  btnLabel.removeAttribute('aria-disabled');
  btnLabel.style.opacity = '';
  btnLabel.style.pointerEvents = '';

  // Loading finished — reset the "<file> running…" text in the drop area.
  const dropPrimary = dropZone.querySelector('.drop-primary');
  if (dropPrimary) dropPrimary.textContent = t('upload.drag');
}

// Reset the file and stage rows to their empty state after a fatal error.
// Because onFileDone / onStageDone are not triggered on the error path, these rows
// would otherwise remain stuck showing "running…".
function resetProgressRows(root: HTMLElement): void {
  const fileRows = root.querySelector<HTMLElement>('#file-rows');
  if (fileRows) {
    fileRows.innerHTML = `<div class="lp-placeholder">${t('upload.no_files')}</div>`;
  }
  const stageRows = root.querySelector<HTMLElement>('#stage-rows');
  if (stageRows) {
    stageRows.innerHTML = STAGE_ORDER.map(s => `
      <div class="lp-stage-row waiting" data-stage="${s}">
        <span class="lp-icon">○</span>
        <span class="lp-label">${escHtml(t(`stage.${s}`))}</span>
        <span class="lp-status">—</span>
      </div>`).join('');
  }
}

function activateResult(root: HTMLElement, result: ValidationResult): void {
  clearLoading(root);
  const btnLabel = root.querySelector<HTMLElement>('#upload-btn-label')!;
  btnLabel.textContent = t('upload.load_another');

  const uploadedName = root.querySelector<HTMLElement>('#uploaded-name');
  if (uploadedName) {
    const fileName = getState().fileName;
    if (fileName) {
      uploadedName.classList.remove('hidden');
      uploadedName.innerHTML = `${t('upload.loaded_file')} <strong>${escHtml(fileName)}</strong> ${engineBadge()}`;
    }
  }

  const scorePanel = root.querySelector<HTMLElement>('#score-panel')!;
  scorePanel.className = 'score-compact';
  scorePanel.innerHTML = renderScoreCompact(result);

  const reportDuration = root.querySelector<HTMLElement>('#report-duration');
  if (reportDuration && getState().reportDurationMs != null) {
    reportDuration.classList.remove('hidden');
    reportDuration.textContent = t('upload.report_ready', { duration: formatReportDuration(getState().reportDurationMs!) });
  }

  const btn = root.querySelector<HTMLButtonElement>('#btn-report')!;
  btn.disabled = false;
  btn.addEventListener('click', () => { setPage('domain'); renderApp(); }, { once: true });

  const fileRows = root.querySelector<HTMLElement>('#file-rows');
  if (fileRows && result.metrics.file_stats.length > 0) {
    fileRows.innerHTML = renderFileStatRows(result.metrics.file_stats);
  }
}

function showError(el: HTMLElement, error: FatalError): void {
  const label = FATAL_CODE_TR[error.code] ?? error.code;
  el.className = 'upload-status error';
  el.innerHTML = `<strong>${escHtml(label)}</strong><p>${escHtml(tFatal(error))}</p>`;
}

function formatSize(kb: number): string {
  return kb >= 1024 ? `${(kb / 1024).toFixed(1)} MB` : `${kb} KB`;
}

function formatReportDuration(ms: number): string {
  return new Intl.NumberFormat(intlLocale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(ms / 1000);
}


// Format an integer with the thousands separator for the app locale.
function formatCount(n: number): string {
  return n.toLocaleString(intlLocale());
}

// The file unit stays singular in the locale; en/fr pluralize by number (stop → stops,
// arrêt → arrêts). tr/ja do not inflect the name by number → it stays unchanged.
//
// Irregular plurals come from the locale via `<anahtar>.plural`: in French,
// `level` = niveau → niveaux is the only unit that breaks the regular `+s` rule
// (15 units measured). Fall back to `+s` when the key is missing — correct for
// English and French when both are regular.
function pluralUnit(label: string, count: number, key?: string): string {
  const locale = getLocale();
  if (locale !== 'en' && locale !== 'fr') return label;
  if (new Intl.PluralRules(intlLocale()).select(count) === 'one') return label;
  if (key) {
    const irregular = t(`${key}.plural`);
    if (irregular !== `${key}.plural`) return irregular;
  }
  return `${label}s`;
}
