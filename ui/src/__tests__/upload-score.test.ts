import { describe, expect, it } from 'vitest';
import { t } from '../i18n';
import { renderScoreCompact } from '../pages/score-summary';
import type { ValidationResult } from '../types';

function result(coverageComplete: boolean | undefined): ValidationResult {
  return {
    reports: {
      r1: { publishable: coverageComplete !== false, coverage_complete: coverageComplete, blocker_notice_ids: [] },
      r5: { score: 96.7, pub_score: 100, spec_score: 100, interop_score: 100, quality_score: 83.3, analytics_score: 100 },
    },
  } as unknown as ValidationResult;
}

describe('score summary on the upload page', () => {
  it('says so when the validation is incomplete', () => {
    const html = renderScoreCompact(result(false));
    expect(html).toContain(t('domain.r1_incomplete_title'));
    expect(html).toContain(t('domain.score_incomplete_warn'));
  });

  it('shows no warning for a complete validation or an older result without the field', () => {
    for (const coverage of [true, undefined]) {
      expect(renderScoreCompact(result(coverage))).not.toContain('rpt-score-warn');
    }
  });
});
