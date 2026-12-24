import { isIncomplete } from '../coverage';
import { t } from '../i18n';
import type { ValidationResult } from '../types';
import { escHtml } from '../escape';

/** The compact score panel on the upload page. */
export function renderScoreCompact(result: ValidationResult): string {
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

  // An unread part cannot cost points, so the score alone would make a damaged feed look clean.
  const warn = isIncomplete(result)
    ? `<div class="rpt-score-warn"><strong>${escHtml(t('domain.r1_incomplete_title'))}.</strong> ${escHtml(t('domain.score_incomplete_warn'))}</div>`
    : '';

  return `
    ${warn}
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
