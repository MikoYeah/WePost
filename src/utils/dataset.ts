import type { RunnerItemResult } from '../types';

export interface RunnerDataset {
  name: string;
  rows: Record<string, string>[];
}

function parseCsvRows(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = '';
  let inQuotes = false;

  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (inQuotes) {
      if (ch === '"') {
        if (text[i + 1] === '"') {
          cell += '"';
          i++;
        } else {
          inQuotes = false;
        }
      } else {
        cell += ch;
      }
    } else if (ch === '"') {
      inQuotes = true;
    } else if (ch === ',') {
      row.push(cell.trim());
      cell = '';
    } else if (ch === '\n' || ch === '\r') {
      if (ch === '\r' && text[i + 1] === '\n') i++;
      row.push(cell.trim());
      if (row.some((c) => c.length > 0)) rows.push(row);
      row = [];
      cell = '';
    } else {
      cell += ch;
    }
  }
  if (cell.length > 0 || row.length > 0) {
    row.push(cell.trim());
    if (row.some((c) => c.length > 0)) rows.push(row);
  }
  return rows;
}

export function parseDatasetContent(fileName: string, rawText: string): RunnerDataset | null {
  const trimmed = rawText.trim();
  if (!trimmed) return null;

  if (trimmed.startsWith('[') || fileName.toLowerCase().endsWith('.json')) {
    try {
      const parsed = JSON.parse(trimmed);
      if (!Array.isArray(parsed) || parsed.length === 0) return null;
      const rows = parsed
        .filter((item): item is Record<string, unknown> => Boolean(item && typeof item === 'object'))
        .map((item) => {
          const rec: Record<string, string> = {};
          for (const [k, v] of Object.entries(item)) {
            rec[k] = v === null || v === undefined ? '' : String(v);
          }
          return rec;
        });
      return rows.length > 0 ? { name: fileName, rows } : null;
    } catch {
      return null;
    }
  }

  const matrix = parseCsvRows(trimmed);
  if (matrix.length < 2) return null;
  const headers = matrix[0];
  const rows: Record<string, string>[] = [];
  for (let i = 1; i < matrix.length; i++) {
    const rec: Record<string, string> = {};
    headers.forEach((h, idx) => {
      if (h) rec[h] = matrix[i][idx] ?? '';
    });
    rows.push(rec);
  }
  return rows.length > 0 ? { name: fileName, rows } : null;
}

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export function buildRunnerHtmlReport(
  collectionName: string,
  results: RunnerItemResult[]
): string {
  const passed = results.filter((r) => r.status === 'passed').length;
  const failed = results.filter((r) => r.status === 'failed').length;
  const totalMs = results.reduce((sum, r) => sum + (r.durationMs || 0), 0);
  const generatedAt = new Date().toLocaleString();

  const rowsHtml = results
    .map(
      (r) => `<tr>
        <td>${r.iteration ? `#${r.iteration}` : '—'}</td>
        <td><span class="badge ${r.status}">${r.status.toUpperCase()}</span></td>
        <td><code>${escapeHtml(r.method)}</code></td>
        <td>${escapeHtml(r.requestName)}</td>
        <td><code>${escapeHtml(r.url)}</code></td>
        <td>${r.httpStatus ?? '—'}</td>
        <td>${r.testsTotal ? `${r.testsPassed ?? 0}/${r.testsTotal}` : '—'}</td>
        <td>${r.durationMs !== undefined ? `${r.durationMs} ms` : '—'}</td>
        <td class="err">${escapeHtml(r.error || '')}</td>
      </tr>`
    )
    .join('\n');

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>WePost Test Report — ${escapeHtml(collectionName)}</title>
  <style>
    body { font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif; margin: 32px; color: #18181b; background: #fafafa; }
    h1 { font-size: 20px; margin: 0 0 6px; }
    .meta { color: #71717a; font-size: 13px; margin-bottom: 20px; }
    .cards { display: flex; gap: 12px; margin-bottom: 20px; }
    .card { background: #fff; border: 1px solid #e4e4e7; border-radius: 8px; padding: 12px 18px; min-width: 110px; }
    .card .k { font-size: 11px; color: #71717a; }
    .card .v { font-size: 20px; font-weight: 600; margin-top: 4px; }
    table { width: 100%; border-collapse: collapse; background: #fff; border: 1px solid #e4e4e7; border-radius: 8px; overflow: hidden; font-size: 12.5px; }
    th, td { text-align: left; padding: 9px 12px; border-bottom: 1px solid #f4f4f5; }
    th { background: #f8f8f9; font-weight: 600; color: #52525b; font-size: 11.5px; }
    .badge { padding: 2px 7px; border-radius: 4px; font-size: 10.5px; font-weight: 600; }
    .passed { background: #dcfce7; color: #15803d; }
    .failed { background: #ffe4e6; color: #be123c; }
    .err { color: #be123c; font-family: ui-monospace, monospace; font-size: 11.5px; }
  </style>
</head>
<body>
  <h1>WePost Collection Report — ${escapeHtml(collectionName)}</h1>
  <div class="meta">Generated at ${escapeHtml(generatedAt)}</div>
  <div class="cards">
    <div class="card"><div class="k">Total</div><div class="v">${results.length}</div></div>
    <div class="card"><div class="k">Passed</div><div class="v" style="color:#15803d">${passed}</div></div>
    <div class="card"><div class="k">Failed</div><div class="v" style="color:#be123c">${failed}</div></div>
    <div class="card"><div class="k">Duration</div><div class="v">${totalMs} ms</div></div>
  </div>
  <table>
    <thead><tr><th>Iter</th><th>Status</th><th>Method</th><th>Request</th><th>URL</th><th>HTTP</th><th>Tests</th><th>Time</th><th>Error</th></tr></thead>
    <tbody>${rowsHtml}</tbody>
  </table>
</body>
</html>`;
}
