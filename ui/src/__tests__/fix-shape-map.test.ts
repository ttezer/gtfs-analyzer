import { beforeAll, describe, expect, it, vi } from 'vitest';
import type { NameIndex, Notice } from '../types';

vi.mock('leaflet', () => ({ default: {} }));
vi.mock('../main', () => ({ renderApp: () => undefined, rerender: () => undefined }));
vi.mock('../validator-client', () => ({ requestShapeCoords: async () => [] }));

describe('GEO_006 on the fix page map', () => {
  let fix: typeof import('../pages/fix');
  beforeAll(async () => {
    vi.stubGlobal('sessionStorage', { getItem: () => null, setItem: () => undefined, removeItem: () => undefined });
    vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined, removeItem: () => undefined });
    fix = await import('../pages/fix');
  });

  const index = (extra: Partial<NameIndex> = {}): NameIndex => ({
    stops: {}, routes: {}, trips: {}, trip_routes: {}, trip_shapes: {}, trip_stops: {}, stop_coords: {}, route_shapes: {},
    shape_coords: { SH1: [[41, 29], [41.1, 29], [41.5, 29]] }, ...extra,
  } as unknown as NameIndex);
  const geo006 = (fields: Partial<Notice>): Notice => ({
    id: 'a', rule_id: 'GEO_006', severity: 'HIGH', entity_type: 'Shape', entity_id: 'SH1', message: '', ...fields,
  } as unknown as Notice);
  // The feed summary has no shape of its own: it draws its example, the longest stretch.
  const summary = geo006({
    entity_type: 'Feed', entity_id: null, observed_value: '51',
    details: { message_variant: 'stop_to_stop', shape_id: 'SH1', segment_index: '1' },
  });

  it('draws the same stretch for one shape and for the feed summary', () => {
    const one = fix.buildMapOptions(geo006({ observed_value: '44.48 km (segment 1→2)' }), index());
    expect(one.extraPolylines?.[0].coords).toEqual([[41.1, 29], [41.5, 29]]);
    expect(one.pins).toHaveLength(2);
    expect(fix.buildMapOptions(summary, index())).toEqual(one);
  });

  it('offers the map only when the shape is known or can be fetched', () => {
    expect(fix.hasMapCoords(summary, index())).toBe(true);
    expect(fix.hasMapCoords(summary, index({ shape_coords: {} }))).toBe(false);
    expect(fix.hasMapCoords(summary, index({ shape_coords: {}, map_data_deferred: true }))).toBe(true);
  });

  it('draws the example shape and its stops for the SHP_012 feed summary', () => {
    const ni = index({ shape_trips: { SH1: 'T1' }, trip_stops: { T1: ['A', 'B'] }, stop_coords: { A: [10, 29], B: [10.1, 29] } } as unknown as Partial<NameIndex>);
    const details = { far_stops: 'A' };
    const one = fix.buildMapOptions(geo006({ rule_id: 'SHP_012', details }), ni);
    const feed = geo006({ rule_id: 'SHP_012', entity_type: 'Feed', entity_id: null, details: { ...details, message_variant: 'feed_summary', example_shape_id: 'SH1' } });
    expect(one.polyline).toHaveLength(3);
    expect(one.pins).toHaveLength(2);
    expect(fix.buildMapOptions(feed, ni)).toEqual(one);
    expect(fix.hasMapCoords(feed, ni)).toBe(true);
  });
});
