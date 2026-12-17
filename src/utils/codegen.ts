import type { BodyType, EnvConfig, TreeNode } from '../types';
import type { CodeLanguage } from '../components/CodeEditor';
import {
  buildFinalUrl,
  buildResolvedBody,
  buildResolvedHeaders,
  getEffectiveBodyType,
  resolveTemplate,
} from './format';

export type CodeGenTargetId =
  | 'curl'
  | 'httpie'
  | 'js-fetch'
  | 'js-axios'
  | 'python-requests'
  | 'go-http'
  | 'rust-reqwest'
  | 'java-httpclient'
  | 'csharp-httpclient'
  | 'php-curl'
  | 'swift-urlsession'
  | 'ruby-nethttp'
  | 'dart-http'
  | 'http-raw';

export interface CodeGenTarget {
  id: CodeGenTargetId;
  label: string;
  group: string;
  badge: string;
  editorLang: CodeLanguage;
}

export const CODEGEN_TARGETS: CodeGenTarget[] = [
  { id: 'curl', label: 'cURL', group: 'Shell', badge: 'SH', editorLang: 'text' },
  { id: 'httpie', label: 'HTTPie', group: 'Shell', badge: 'SH', editorLang: 'text' },
  { id: 'js-fetch', label: 'Fetch API', group: 'JavaScript', badge: 'JS', editorLang: 'javascript' },
  { id: 'js-axios', label: 'Axios', group: 'JavaScript', badge: 'JS', editorLang: 'javascript' },
  { id: 'python-requests', label: 'Requests', group: 'Python', badge: 'PY', editorLang: 'text' },
  { id: 'go-http', label: 'net/http', group: 'Go', badge: 'GO', editorLang: 'text' },
  { id: 'rust-reqwest', label: 'reqwest', group: 'Rust', badge: 'RS', editorLang: 'text' },
  { id: 'java-httpclient', label: 'HttpClient', group: 'Java', badge: 'JV', editorLang: 'text' },
  { id: 'csharp-httpclient', label: 'HttpClient', group: 'C#', badge: 'C#', editorLang: 'text' },
  { id: 'php-curl', label: 'cURL', group: 'PHP', badge: 'PHP', editorLang: 'text' },
  { id: 'swift-urlsession', label: 'URLSession', group: 'Swift', badge: 'SW', editorLang: 'text' },
  { id: 'ruby-nethttp', label: 'Net::HTTP', group: 'Ruby', badge: 'RB', editorLang: 'text' },
  { id: 'dart-http', label: 'http', group: 'Dart', badge: 'DT', editorLang: 'text' },
  { id: 'http-raw', label: 'Raw HTTP/1.1', group: 'Wire', badge: 'HTTP', editorLang: 'text' },
];

const EMPTY_ENV: EnvConfig = { id: 'env-none', name: 'No Environment', vars: {} };

interface NormalizedRequest {
  method: string;
  url: string;
  headers: [string, string][];
  bodyType: BodyType;
  body: string | null;
  formPairs: [string, string][];
  multipart: { key: string; value: string; kind: 'text' | 'file' }[];
}

function normalizeRequest(node: TreeNode, env: EnvConfig, resolveEnv: boolean): NormalizedRequest {
  const effectiveEnv = resolveEnv ? env : EMPTY_ENV;
  const method = (node.method || 'GET').toUpperCase();
  const bodyType = method === 'GET' ? 'none' : getEffectiveBodyType(node);
  const url = buildFinalUrl(node.url || '', node.params, effectiveEnv, node.auth);
  const headersMap = buildResolvedHeaders(node.headers, effectiveEnv, node.auth, bodyType);
  const headers = Object.entries(headersMap);
  const body = buildResolvedBody(node, effectiveEnv);

  const formPairs: [string, string][] =
    bodyType === 'form'
      ? (node.formParams || [])
          .filter((p) => p.enabled && p.key.trim())
          .map((p) => [
            resolveTemplate(p.key.trim(), effectiveEnv),
            resolveTemplate(p.value, effectiveEnv),
          ])
      : [];

  const multipart =
    bodyType === 'multipart'
      ? (node.multipartFields || [])
          .filter((f) => f.enabled && f.key.trim() && (f.kind === 'text' || f.value.trim()))
          .map((f) => ({
            key: resolveTemplate(f.key.trim(), effectiveEnv),
            value: f.kind === 'file' ? f.value : resolveTemplate(f.value, effectiveEnv),
            kind: f.kind,
          }))
      : [];

  return { method, url, headers, bodyType, body, formPairs, multipart };
}

function shSingle(s: string): string {
  return `'${s.replace(/'/g, `'\\''`)}'`;
}

function jsString(s: string): string {
  return JSON.stringify(s);
}

function pyString(s: string): string {
  return JSON.stringify(s);
}

function goString(s: string): string {
  return JSON.stringify(s);
}

function tryParseJson(raw: string | null): unknown | undefined {
  if (!raw) return undefined;
  try {
    return JSON.parse(raw);
  } catch {
    return undefined;
  }
}

function indentLines(text: string, spaces: number): string {
  const pad = ' '.repeat(spaces);
  return text
    .split('\n')
    .map((line, i) => (i === 0 ? line : `${pad}${line}`))
    .join('\n');
}

function genCurl(req: NormalizedRequest): string {
  const parts: string[] = [`curl -X ${req.method} ${shSingle(req.url || 'https://api.example.com')}`];
  for (const [k, v] of req.headers) {
    parts.push(`  -H ${shSingle(`${k}: ${v}`)}`);
  }
  if (req.bodyType === 'multipart' && req.multipart.length > 0) {
    for (const f of req.multipart) {
      const expr = f.kind === 'file' ? `${f.key}=@${f.value}` : `${f.key}=${f.value}`;
      parts.push(`  -F ${shSingle(expr)}`);
    }
  } else if (req.bodyType === 'form' && req.formPairs.length > 0) {
    for (const [k, v] of req.formPairs) {
      parts.push(`  --data-urlencode ${shSingle(`${k}=${v}`)}`);
    }
  } else if (req.body) {
    parts.push(`  -d ${shSingle(req.body)}`);
  }
  return parts.join(' \\\n');
}

function genJsFetch(req: NormalizedRequest): string {
  const lines: string[] = [];
  let bodyExpr: string | null = null;

  if (req.bodyType === 'multipart' && req.multipart.length > 0) {
    lines.push('const formData = new FormData();');
    for (const f of req.multipart) {
      if (f.kind === 'file') {
        lines.push(`// Attach file: ${f.value}`);
        lines.push(`formData.append(${jsString(f.key)}, fileBlob, ${jsString(f.value.split('/').pop() || 'file')});`);
      } else {
        lines.push(`formData.append(${jsString(f.key)}, ${jsString(f.value)});`);
      }
    }
    lines.push('');
    bodyExpr = 'formData';
  } else if (req.bodyType === 'form' && req.formPairs.length > 0) {
    lines.push('const params = new URLSearchParams();');
    for (const [k, v] of req.formPairs) {
      lines.push(`params.append(${jsString(k)}, ${jsString(v)});`);
    }
    lines.push('');
    bodyExpr = 'params';
  } else if (req.body) {
    const parsed = req.bodyType === 'json' ? tryParseJson(req.body) : undefined;
    bodyExpr =
      parsed !== undefined
        ? `JSON.stringify(${indentLines(JSON.stringify(parsed, null, 2), 2)})`
        : jsString(req.body);
  }

  lines.push(`const response = await fetch(${jsString(req.url)}, {`);
  lines.push(`  method: ${jsString(req.method)},`);
  if (req.headers.length > 0) {
    lines.push('  headers: {');
    for (const [k, v] of req.headers) {
      lines.push(`    ${jsString(k)}: ${jsString(v)},`);
    }
    lines.push('  },');
  }
  if (bodyExpr) {
    lines.push(`  body: ${bodyExpr},`);
  }
  lines.push('});');
  lines.push('');
  lines.push('const data = await response.json();');
  lines.push('console.log(data);');
  return lines.join('\n');
}

function genJsAxios(req: NormalizedRequest): string {
  const lines: string[] = ["import axios from 'axios';", ''];
  let dataExpr: string | null = null;

  if (req.bodyType === 'multipart' && req.multipart.length > 0) {
    lines.push('const formData = new FormData();');
    for (const f of req.multipart) {
      if (f.kind === 'file') {
        lines.push(`// Attach file: ${f.value}`);
        lines.push(`formData.append(${jsString(f.key)}, fileBlob);`);
      } else {
        lines.push(`formData.append(${jsString(f.key)}, ${jsString(f.value)});`);
      }
    }
    lines.push('');
    dataExpr = 'formData';
  } else if (req.bodyType === 'form' && req.formPairs.length > 0) {
    lines.push('const data = new URLSearchParams({');
    for (const [k, v] of req.formPairs) {
      lines.push(`  ${jsString(k)}: ${jsString(v)},`);
    }
    lines.push('});');
    lines.push('');
    dataExpr = 'data';
  } else if (req.body) {
    const parsed = req.bodyType === 'json' ? tryParseJson(req.body) : undefined;
    dataExpr =
      parsed !== undefined
        ? indentLines(JSON.stringify(parsed, null, 2), 2)
        : jsString(req.body);
  }

  lines.push('const { data: result } = await axios.request({');
  lines.push(`  method: ${jsString(req.method)},`);
  lines.push(`  url: ${jsString(req.url)},`);
  if (req.headers.length > 0) {
    lines.push('  headers: {');
    for (const [k, v] of req.headers) {
      lines.push(`    ${jsString(k)}: ${jsString(v)},`);
    }
    lines.push('  },');
  }
  if (dataExpr) {
    lines.push(`  data: ${dataExpr},`);
  }
  lines.push('});');
  lines.push('');
  lines.push('console.log(result);');
  return lines.join('\n');
}

function toPythonLiteral(val: unknown, indent = 0): string {
  const pad = ' '.repeat(indent);
  const inner = ' '.repeat(indent + 4);
  if (val === null) return 'None';
  if (typeof val === 'boolean') return val ? 'True' : 'False';
  if (typeof val === 'number') return String(val);
  if (typeof val === 'string') return pyString(val);
  if (Array.isArray(val)) {
    if (val.length === 0) return '[]';
    return `[\n${val.map((v) => `${inner}${toPythonLiteral(v, indent + 4)}`).join(',\n')},\n${pad}]`;
  }
  if (typeof val === 'object') {
    const entries = Object.entries(val as Record<string, unknown>);
    if (entries.length === 0) return '{}';
    return `{\n${entries
      .map(([k, v]) => `${inner}${pyString(k)}: ${toPythonLiteral(v, indent + 4)}`)
      .join(',\n')},\n${pad}}`;
  }
  return pyString(String(val));
}

function genPythonRequests(req: NormalizedRequest): string {
  const lines: string[] = ['import requests', ''];
  lines.push(`url = ${pyString(req.url)}`);

  if (req.headers.length > 0) {
    lines.push('headers = {');
    for (const [k, v] of req.headers) {
      lines.push(`    ${pyString(k)}: ${pyString(v)},`);
    }
    lines.push('}');
  }

  const callArgs: string[] = [pyString(req.method), 'url'];
  if (req.headers.length > 0) callArgs.push('headers=headers');

  if (req.bodyType === 'multipart' && req.multipart.length > 0) {
    const textFields = req.multipart.filter((f) => f.kind === 'text');
    const fileFields = req.multipart.filter((f) => f.kind === 'file');
    if (textFields.length > 0) {
      lines.push('data = {');
      for (const f of textFields) lines.push(`    ${pyString(f.key)}: ${pyString(f.value)},`);
      lines.push('}');
      callArgs.push('data=data');
    }
    if (fileFields.length > 0) {
      lines.push('files = {');
      for (const f of fileFields) {
        lines.push(`    ${pyString(f.key)}: open(${pyString(f.value)}, "rb"),`);
      }
      lines.push('}');
      callArgs.push('files=files');
    }
  } else if (req.bodyType === 'form' && req.formPairs.length > 0) {
    lines.push('payload = {');
    for (const [k, v] of req.formPairs) {
      lines.push(`    ${pyString(k)}: ${pyString(v)},`);
    }
    lines.push('}');
    callArgs.push('data=payload');
  } else if (req.body) {
    const parsed = req.bodyType === 'json' ? tryParseJson(req.body) : undefined;
    if (parsed !== undefined) {
      lines.push(`payload = ${toPythonLiteral(parsed, 0)}`);
      callArgs.push('json=payload');
    } else {
      lines.push(`payload = ${pyString(req.body)}`);
      callArgs.push('data=payload');
    }
  }

  lines.push('');
  lines.push(`response = requests.request(${callArgs.join(', ')})`);
  lines.push('print(response.status_code)');
  lines.push('print(response.text)');
  return lines.join('\n');
}

function genGoHttp(req: NormalizedRequest): string {
  const hasBody = Boolean(req.body || (req.bodyType === 'multipart' && req.multipart.length > 0));
  const isMultipart = req.bodyType === 'multipart' && req.multipart.length > 0;
  const imports = ['"fmt"', '"io"', '"net/http"'];
  if (isMultipart) {
    imports.push('"bytes"', '"mime/multipart"');
    if (req.multipart.some((f) => f.kind === 'file')) imports.push('"os"', '"path/filepath"');
  } else if (hasBody) {
    imports.push('"strings"');
  }
  imports.sort();

  const lines: string[] = [
    'package main',
    '',
    'import (',
    ...imports.map((imp) => `\t${imp}`),
    ')',
    '',
    'func main() {',
  ];

  let bodyVar = 'nil';
  if (isMultipart) {
    lines.push('\tbody := &bytes.Buffer{}');
    lines.push('\twriter := multipart.NewWriter(body)');
    for (const f of req.multipart) {
      if (f.kind === 'file') {
        lines.push(`\tfile, err := os.Open(${goString(f.value)})`);
        lines.push('\tif err != nil { panic(err) }');
        lines.push('\tdefer file.Close()');
        lines.push(`\tpart, _ := writer.CreateFormFile(${goString(f.key)}, filepath.Base(${goString(f.value)}))`);
        lines.push('\t_, _ = io.Copy(part, file)');
      } else {
        lines.push(`\t_ = writer.WriteField(${goString(f.key)}, ${goString(f.value)})`);
      }
    }
    lines.push('\t_ = writer.Close()');
    lines.push('');
    bodyVar = 'body';
  } else if (req.body) {
    lines.push(`\tpayload := strings.NewReader(${goString(req.body)})`);
    bodyVar = 'payload';
  }

  lines.push(`\treq, err := http.NewRequest(${goString(req.method)}, ${goString(req.url)}, ${bodyVar})`);
  lines.push('\tif err != nil {');
  lines.push('\t\tpanic(err)');
  lines.push('\t}');

  for (const [k, v] of req.headers) {
    lines.push(`\treq.Header.Set(${goString(k)}, ${goString(v)})`);
  }
  if (isMultipart) {
    lines.push('\treq.Header.Set("Content-Type", writer.FormDataContentType())');
  }

  lines.push('');
  lines.push('\tresp, err := http.DefaultClient.Do(req)');
  lines.push('\tif err != nil {');
  lines.push('\t\tpanic(err)');
  lines.push('\t}');
  lines.push('\tdefer resp.Body.Close()');
  lines.push('');
  lines.push('\tresBody, _ := io.ReadAll(resp.Body)');
  lines.push('\tfmt.Println(resp.Status)');
  lines.push('\tfmt.Println(string(resBody))');
  lines.push('}');
  return lines.join('\n');
}

function genRustReqwest(req: NormalizedRequest): string {
  const methodFn = ['GET', 'POST', 'PUT', 'DELETE', 'PATCH'].includes(req.method)
    ? req.method.toLowerCase()
    : null;
  const lines: string[] = [
    '#[tokio::main]',
    'async fn main() -> Result<(), Box<dyn std::error::Error>> {',
    '    let client = reqwest::Client::new();',
    '',
  ];

  if (methodFn) {
    lines.push(`    let resp = client.${methodFn}(${goString(req.url)})`);
  } else {
    lines.push(
      `    let resp = client.request(reqwest::Method::from_bytes(b${goString(req.method)})?, ${goString(req.url)})`
    );
  }

  for (const [k, v] of req.headers) {
    lines.push(`        .header(${goString(k)}, ${goString(v)})`);
  }

  if (req.bodyType === 'form' && req.formPairs.length > 0) {
    lines.push('        .form(&[');
    for (const [k, v] of req.formPairs) {
      lines.push(`            (${goString(k)}, ${goString(v)}),`);
    }
    lines.push('        ])');
  } else if (req.bodyType === 'multipart' && req.multipart.length > 0) {
    lines.push('        .multipart(reqwest::multipart::Form::new()');
    for (const f of req.multipart) {
      if (f.kind === 'file') {
        lines.push(`            // .file(${goString(f.key)}, ${goString(f.value)}).await?`);
      } else {
        lines.push(`            .text(${goString(f.key)}, ${goString(f.value)})`);
      }
    }
    lines.push('        )');
  } else if (req.body) {
    lines.push(`        .body(${goString(req.body)})`);
  }

  lines.push('        .send()');
  lines.push('        .await?;');
  lines.push('');
  lines.push('    println!("Status: {}", resp.status());');
  lines.push('    println!("{}", resp.text().await?);');
  lines.push('    Ok(())');
  lines.push('}');
  return lines.join('\n');
}

function genJavaHttpClient(req: NormalizedRequest): string {
  const lines: string[] = [
    'import java.net.URI;',
    'import java.net.http.HttpClient;',
    'import java.net.http.HttpRequest;',
    'import java.net.http.HttpResponse;',
    '',
    'HttpClient client = HttpClient.newHttpClient();',
    '',
    'HttpRequest request = HttpRequest.newBuilder()',
    `    .uri(URI.create(${goString(req.url)}))`,
  ];

  for (const [k, v] of req.headers) {
    lines.push(`    .header(${goString(k)}, ${goString(v)})`);
  }

  const publisher = req.body
    ? `HttpRequest.BodyPublishers.ofString(${goString(req.body)})`
    : 'HttpRequest.BodyPublishers.noBody()';
  lines.push(`    .method(${goString(req.method)}, ${publisher})`);
  lines.push('    .build();');
  lines.push('');
  lines.push('HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());');
  lines.push('System.out.println(response.statusCode());');
  lines.push('System.out.println(response.body());');
  return lines.join('\n');
}

function genRawHttp(req: NormalizedRequest): string {
  let host = 'api.example.com';
  let path = '/';
  try {
    const parsed = new URL(req.url.startsWith('http') ? req.url : `https://${req.url}`);
    host = parsed.host;
    path = `${parsed.pathname}${parsed.search}` || '/';
  } catch {
    path = req.url || '/';
  }

  const lines: string[] = [`${req.method} ${path} HTTP/1.1`, `Host: ${host}`];
  for (const [k, v] of req.headers) {
    if (k.toLowerCase() === 'host') continue;
    lines.push(`${k}: ${v}`);
  }
  if (req.body) {
    lines.push(`Content-Length: ${new TextEncoder().encode(req.body).length}`);
    lines.push('');
    lines.push(req.body);
  } else if (req.bodyType === 'multipart' && req.multipart.length > 0) {
    const boundary = '----WePostFormBoundary';
    lines.push(`Content-Type: multipart/form-data; boundary=${boundary}`);
    lines.push('');
    for (const f of req.multipart) {
      lines.push(`--${boundary}`);
      if (f.kind === 'file') {
        const fname = f.value.split('/').pop() || 'file';
        lines.push(`Content-Disposition: form-data; name="${f.key}"; filename="${fname}"`);
        lines.push('');
        lines.push(`<binary content of ${f.value}>`);
      } else {
        lines.push(`Content-Disposition: form-data; name="${f.key}"`);
        lines.push('');
        lines.push(f.value);
      }
    }
    lines.push(`--${boundary}--`);
  }
  return lines.join('\n');
}

function genHttpie(req: NormalizedRequest): string {
  const parts: string[] = [`http ${req.method} ${shSingle(req.url || 'https://api.example.com')}`];
  for (const [k, v] of req.headers) {
    parts.push(`  ${shSingle(`${k}:${v}`)}`);
  }
  if (req.body) {
    return `echo ${shSingle(req.body)} | \\\n  ${parts.join(' \\\n  ')}`;
  }
  return parts.join(' \\\n');
}

function genPhpCurl(req: NormalizedRequest): string {
  const lines: string[] = ['<?php', '$ch = curl_init();', 'curl_setopt_array($ch, ['];
  lines.push(`  CURLOPT_URL => ${goString(req.url)},`);
  lines.push('  CURLOPT_RETURNTRANSFER => true,');
  lines.push(`  CURLOPT_CUSTOMREQUEST => ${goString(req.method)},`);
  if (req.headers.length > 0) {
    lines.push('  CURLOPT_HTTPHEADER => [');
    for (const [k, v] of req.headers) lines.push(`    ${goString(`${k}: ${v}`)},`);
    lines.push('  ],');
  }
  if (req.body) {
    lines.push(`  CURLOPT_POSTFIELDS => ${goString(req.body)},`);
  }
  lines.push(']);', '$response = curl_exec($ch);', 'curl_close($ch);', 'echo $response;');
  return lines.join('\n');
}

function genCSharpHttp(req: NormalizedRequest): string {
  const lines: string[] = [
    'using System.Net.Http;',
    'using System.Text;',
    '',
    'using var client = new HttpClient();',
    `using var request = new HttpRequestMessage(new HttpMethod(${goString(req.method)}), ${goString(req.url)});`,
  ];
  let contentType = 'application/json';
  for (const [k, v] of req.headers) {
    if (k.toLowerCase() === 'content-type') {
      contentType = v;
    } else {
      lines.push(`request.Headers.TryAddWithoutValidation(${goString(k)}, ${goString(v)});`);
    }
  }
  if (req.body) {
    lines.push(`request.Content = new StringContent(${goString(req.body)}, Encoding.UTF8, ${goString(contentType)});`);
  }
  lines.push('var response = await client.SendAsync(request);');
  lines.push('Console.WriteLine(await response.Content.ReadAsStringAsync());');
  return lines.join('\n');
}

function genSwiftUrlSession(req: NormalizedRequest): string {
  const lines: string[] = [
    'import Foundation',
    '',
    `var request = URLRequest(url: URL(string: ${goString(req.url)})!)`,
    `request.httpMethod = ${goString(req.method)}`,
  ];
  for (const [k, v] of req.headers) {
    lines.push(`request.setValue(${goString(v)}, forHTTPHeaderField: ${goString(k)})`);
  }
  if (req.body) {
    lines.push(`request.httpBody = ${goString(req.body)}.data(using: .utf8)`);
  }
  lines.push('');
  lines.push('let (data, response) = try await URLSession.shared.data(for: request)');
  lines.push('print(String(data: data, encoding: .utf8) ?? "")');
  return lines.join('\n');
}

function genRubyNetHttp(req: NormalizedRequest): string {
  const lines: string[] = [
    "require 'net/http'",
    "require 'uri'",
    '',
    `uri = URI.parse(${goString(req.url)})`,
    'http = Net::HTTP.new(uri.host, uri.port)',
    'http.use_ssl = uri.scheme == "https"',
    '',
    `request = Net::HTTP::${req.method.charAt(0) + req.method.slice(1).toLowerCase()}.new(uri.request_uri)`,
  ];
  for (const [k, v] of req.headers) {
    lines.push(`request[${goString(k)}] = ${goString(v)}`);
  }
  if (req.body) {
    lines.push(`request.body = ${goString(req.body)}`);
  }
  lines.push('response = http.request(request)');
  lines.push('puts response.code');
  lines.push('puts response.body');
  return lines.join('\n');
}

function genDartHttp(req: NormalizedRequest): string {
  const lines: string[] = [
    "import 'package:http/http.dart' as http;",
    '',
    'Future<void> main() async {',
    `  final request = http.Request(${goString(req.method)}, Uri.parse(${goString(req.url)}));`,
  ];
  if (req.headers.length > 0) {
    lines.push('  request.headers.addAll({');
    for (const [k, v] of req.headers) lines.push(`    ${goString(k)}: ${goString(v)},`);
    lines.push('  });');
  }
  if (req.body) {
    lines.push(`  request.body = ${goString(req.body)};`);
  }
  lines.push('  final streamed = await request.send();');
  lines.push('  print(streamed.statusCode);');
  lines.push('  print(await streamed.stream.bytesToString());');
  lines.push('}');
  return lines.join('\n');
}

export function generateCodeSnippet(
  target: CodeGenTargetId,
  node: TreeNode,
  env: EnvConfig,
  resolveEnv = true
): string {
  const req = normalizeRequest(node, env, resolveEnv);
  switch (target) {
    case 'curl':
      return genCurl(req);
    case 'httpie':
      return genHttpie(req);
    case 'js-fetch':
      return genJsFetch(req);
    case 'js-axios':
      return genJsAxios(req);
    case 'python-requests':
      return genPythonRequests(req);
    case 'go-http':
      return genGoHttp(req);
    case 'rust-reqwest':
      return genRustReqwest(req);
    case 'java-httpclient':
      return genJavaHttpClient(req);
    case 'csharp-httpclient':
      return genCSharpHttp(req);
    case 'php-curl':
      return genPhpCurl(req);
    case 'swift-urlsession':
      return genSwiftUrlSession(req);
    case 'ruby-nethttp':
      return genRubyNetHttp(req);
    case 'dart-http':
      return genDartHttp(req);
    case 'http-raw':
      return genRawHttp(req);
  }
}
