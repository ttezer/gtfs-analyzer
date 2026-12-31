import { test, expect } from '@playwright/test';
import { crc32, deflateRawSync } from 'zlib';

// K1 reads the first 16 MB of a streamed file; a wrong checksum past that is found by K2 only.
const K1_SAMPLE_BYTES = 16 * 1024 * 1024;

function zipOf(files: Record<string, string>, damaged?: string): Buffer {
  const local: Buffer[] = [];
  const central: Buffer[] = [];
  let offset = 0;
  for (const [name, text] of Object.entries(files)) {
    const raw = Buffer.from(text);
    const data = deflateRawSync(raw);
    const common = Buffer.alloc(26);
    common.writeUInt16LE(20, 0);
    common.writeUInt16LE(8, 4);
    common.writeUInt16LE(0x21, 8);
    common.writeUInt32LE((crc32(raw) ^ (name === damaged ? 1 : 0)) >>> 0, 10);
    common.writeUInt32LE(data.length, 14);
    common.writeUInt32LE(raw.length, 18);
    common.writeUInt16LE(name.length, 22);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(offset, 10);
    local.push(Buffer.from('PK\x03\x04'), common, Buffer.from(name), data);
    central.push(Buffer.from('PK\x01\x02'), Buffer.from([20, 0]), common, tail, Buffer.from(name));
    offset += 30 + name.length + data.length;
  }
  const directory = Buffer.concat(central);
  const count = Object.keys(files).length;
  const end = Buffer.alloc(22);
  end.write('PK\x05\x06', 0, 'latin1');
  end.writeUInt16LE(count, 8);
  end.writeUInt16LE(count, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...local, directory, end]);
}

function feed(): Record<string, string> {
  const trips = ['route_id,service_id,trip_id'];
  const times = ['trip_id,arrival_time,departure_time,stop_id,stop_sequence'];
  let size = 0;
  for (let i = 0; size < K1_SAMPLE_BYTES + 1024 * 1024; i++) {
    trips.push(`R1,WK,T${i}`);
    for (const row of [`T${i},08:00:00,08:00:00,S1,1`, `T${i},08:10:00,08:10:00,S2,2`]) {
      times.push(row);
      size += row.length + 1;
    }
  }
  return {
    'agency.txt': 'agency_id,agency_name,agency_url,agency_timezone\nA1,Test,https://example.com,Europe/Istanbul\n',
    'stops.txt': 'stop_id,stop_name,stop_lat,stop_lon\nS1,First,41.00,29.00\nS2,Second,41.02,29.02\n',
    'routes.txt': 'route_id,agency_id,route_short_name,route_type\nR1,A1,1,3\n',
    'calendar.txt': 'service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nWK,1,1,1,1,1,1,1,20260101,20301231\n',
    'trips.txt': trips.join('\n') + '\n',
    'stop_times.txt': times.join('\n') + '\n',
  };
}

test('akışla okunan dosya ZIP içinde bozuksa doğrulama durur ve dosyanın adı yazılır', async ({ page }) => {
  test.setTimeout(90_000);
  const files = feed();
  const upload = async (buffer: Buffer) => {
    await page.goto('/');
    await page.locator('#file-input').setInputFiles({ name: 'feed.zip', mimeType: 'application/zip', buffer });
  };
  const score = page.locator('#score-panel.score-compact');
  const error = page.locator('.upload-status.error');

  // The same feed with the right checksum gives a report, so the checksum is the only cause below.
  await upload(zipOf(files));
  await expect(score).toBeVisible({ timeout: 40_000 });

  await upload(zipOf(files, 'stop_times.txt'));
  await expect(error).toBeVisible({ timeout: 40_000 });
  await expect(error).toContainText('stop_times.txt');
  await expect(error).toContainText('CRC32');
  await expect(score).not.toBeVisible();
  await expect(page.locator('#drop-zone.loading')).not.toBeVisible();
});
