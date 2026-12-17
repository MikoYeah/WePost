export interface ProtoField {
  name: string;
  type: string;
  number: number;
  repeated: boolean;
}

export interface ProtoMessage {
  name: string;
  fields: ProtoField[];
}

export interface ProtoRpc {
  service: string;
  fullService: string;
  name: string;
  fullMethod: string;
  inputType: string;
  outputType: string;
  clientStreaming: boolean;
  serverStreaming: boolean;
}

export interface ParsedProtoSchema {
  packageName: string;
  services: { name: string; fullName: string; methods: ProtoRpc[] }[];
  messages: Record<string, ProtoMessage>;
  enums: Record<string, Record<string, number>>;
}

export const SAMPLE_PROTO = `syntax = "proto3";

package hello;

service HelloService {
  rpc SayHello (HelloRequest) returns (HelloResponse);
  rpc LotsOfReplies (HelloRequest) returns (stream HelloResponse);
}

message HelloRequest {
  string greeting = 1;
}

message HelloResponse {
  string reply = 1;
}
`;

function stripProtoComments(src: string): string {
  return src
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\/\/[^\n]*/g, '');
}

function findMatchingBrace(src: string, openIdx: number): number {
  let depth = 0;
  for (let i = openIdx; i < src.length; i++) {
    if (src[i] === '{') depth++;
    else if (src[i] === '}') {
      depth--;
      if (depth === 0) return i;
    }
  }
  return src.length - 1;
}

export function parseProtoSchema(raw: string): ParsedProtoSchema {
  const src = stripProtoComments(raw);
  const pkgMatch = /\bpackage\s+([\w.]+)\s*;/.exec(src);
  const packageName = pkgMatch ? pkgMatch[1] : '';

  const messages: Record<string, ProtoMessage> = {};
  const enums: Record<string, Record<string, number>> = {};
  const services: { name: string; fullName: string; methods: ProtoRpc[] }[] = [];

  // Parse top-level & nested messages
  const msgRegex = /\bmessage\s+(\w+)\s*\{/g;
  let m: RegExpExecArray | null;
  while ((m = msgRegex.exec(src)) !== null) {
    const msgName = m[1];
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBrace(src, openIdx);
    const body = src.slice(openIdx + 1, closeIdx);
    const fields: ProtoField[] = [];

    // Strip nested message/enum/oneof blocks before reading direct fields
    let flat = '';
    let depth = 0;
    for (let i = 0; i < body.length; i++) {
      if (body[i] === '{') depth++;
      else if (body[i] === '}') depth = Math.max(0, depth - 1);
      else if (depth === 0) flat += body[i];
    }

    const fieldRegex = /(repeated|optional|required)?\s*([\w.]+)\s+(\w+)\s*=\s*(\d+)\s*(?:\[[^\]]*\])?\s*;/g;
    let fm: RegExpExecArray | null;
    while ((fm = fieldRegex.exec(flat)) !== null) {
      const fType = fm[2];
      if (['option', 'reserved', 'extensions', 'syntax', 'import'].includes(fType)) continue;
      fields.push({
        repeated: fm[1] === 'repeated',
        type: fType.split('.').pop() || fType,
        name: fm[3],
        number: Number(fm[4]),
      });
    }
    messages[msgName] = { name: msgName, fields };
  }

  // Parse enums
  const enumRegex = /\benum\s+(\w+)\s*\{/g;
  while ((m = enumRegex.exec(src)) !== null) {
    const enumName = m[1];
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBrace(src, openIdx);
    const body = src.slice(openIdx + 1, closeIdx);
    const entries: Record<string, number> = {};
    const entryRegex = /(\w+)\s*=\s*(-?\d+)\s*;/g;
    let em: RegExpExecArray | null;
    while ((em = entryRegex.exec(body)) !== null) {
      entries[em[1]] = Number(em[2]);
    }
    enums[enumName] = entries;
  }

  // Parse services & RPCs
  const svcRegex = /\bservice\s+(\w+)\s*\{/g;
  while ((m = svcRegex.exec(src)) !== null) {
    const svcName = m[1];
    const fullService = packageName ? `${packageName}.${svcName}` : svcName;
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBrace(src, openIdx);
    const body = src.slice(openIdx + 1, closeIdx);
    const methods: ProtoRpc[] = [];
    const rpcRegex =
      /\brpc\s+(\w+)\s*\(\s*(stream\s+)?([\w.]+)\s*\)\s*returns\s*\(\s*(stream\s+)?([\w.]+)\s*\)/g;
    let rm: RegExpExecArray | null;
    while ((rm = rpcRegex.exec(body)) !== null) {
      methods.push({
        service: svcName,
        fullService,
        name: rm[1],
        fullMethod: `${fullService}/${rm[1]}`,
        clientStreaming: Boolean(rm[2]),
        inputType: rm[3].split('.').pop() || rm[3],
        serverStreaming: Boolean(rm[4]),
        outputType: rm[5].split('.').pop() || rm[5],
      });
    }
    services.push({ name: svcName, fullName: fullService, methods });
  }

  return { packageName, services, messages, enums };
}

export function buildSampleMessageJson(
  messageName: string,
  schema: ParsedProtoSchema,
  depth = 0
): Record<string, unknown> {
  const msg = schema.messages[messageName];
  if (!msg || depth > 3) return {};
  const obj: Record<string, unknown> = {};
  for (const f of msg.fields) {
    let val: unknown;
    switch (f.type) {
      case 'string':
        val = '';
        break;
      case 'bool':
        val = false;
        break;
      case 'int32':
      case 'int64':
      case 'uint32':
      case 'uint64':
      case 'sint32':
      case 'sint64':
      case 'fixed32':
      case 'fixed64':
      case 'sfixed32':
      case 'sfixed64':
      case 'float':
      case 'double':
        val = 0;
        break;
      case 'bytes':
        val = '';
        break;
      default:
        if (schema.enums[f.type]) {
          val = Object.keys(schema.enums[f.type])[0] ?? 0;
        } else if (schema.messages[f.type]) {
          val = buildSampleMessageJson(f.type, schema, depth + 1);
        } else {
          val = '';
        }
    }
    obj[f.name] = f.repeated ? [val] : val;
  }
  return obj;
}

// ─── Minimal RFC-Compliant Protobuf Binary Wire Encoder & Decoder ───

function writeVarint(buf: number[], value: bigint | number) {
  let v = typeof value === 'bigint' ? BigInt.asUintN(64, value) : BigInt.asUintN(64, BigInt(Math.trunc(value)));
  while (v > 0x7fn) {
    buf.push(Number((v & 0x7fn) | 0x80n));
    v >>= 7n;
  }
  buf.push(Number(v));
}

function zigzag32(n: number): number {
  return ((n << 1) ^ (n >> 31)) >>> 0;
}

function zigzag64(n: bigint): bigint {
  return (n << 1n) ^ (n >> 63n);
}

function readVarint(bytes: Uint8Array, pos: number): { value: bigint; next: number } {
  let result = 0n;
  let shift = 0n;
  let i = pos;
  while (i < bytes.length && shift < 70n) {
    const b = BigInt(bytes[i++]);
    result |= (b & 0x7fn) << shift;
    if ((b & 0x80n) === 0n) break;
    shift += 7n;
  }
  return { value: result, next: i };
}

function encodeFieldValue(
  buf: number[],
  field: ProtoField,
  val: unknown,
  schema: ParsedProtoSchema
) {
  if (val === undefined || val === null) return;
  const enc = new TextEncoder();

  switch (field.type) {
    case 'string': {
      const bytes = enc.encode(String(val));
      writeVarint(buf, (field.number << 3) | 2);
      writeVarint(buf, bytes.length);
      for (const b of bytes) buf.push(b);
      break;
    }
    case 'bytes': {
      const binStr = atob(String(val));
      writeVarint(buf, (field.number << 3) | 2);
      writeVarint(buf, binStr.length);
      for (let i = 0; i < binStr.length; i++) buf.push(binStr.charCodeAt(i));
      break;
    }
    case 'bool': {
      writeVarint(buf, (field.number << 3) | 0);
      writeVarint(buf, val ? 1 : 0);
      break;
    }
    case 'int32':
    case 'uint32':
    case 'int64':
    case 'uint64': {
      writeVarint(buf, (field.number << 3) | 0);
      writeVarint(buf, BigInt(Math.trunc(Number(val) || 0)));
      break;
    }
    case 'sint32': {
      writeVarint(buf, (field.number << 3) | 0);
      writeVarint(buf, zigzag32(Number(val) || 0));
      break;
    }
    case 'sint64': {
      writeVarint(buf, (field.number << 3) | 0);
      writeVarint(buf, zigzag64(BigInt(Math.trunc(Number(val) || 0))));
      break;
    }
    case 'float':
    case 'fixed32':
    case 'sfixed32': {
      writeVarint(buf, (field.number << 3) | 5);
      const ab = new ArrayBuffer(4);
      const dv = new DataView(ab);
      if (field.type === 'float') dv.setFloat32(0, Number(val) || 0, true);
      else if (field.type === 'fixed32') dv.setUint32(0, Number(val) || 0, true);
      else dv.setInt32(0, Number(val) || 0, true);
      for (const b of new Uint8Array(ab)) buf.push(b);
      break;
    }
    case 'double':
    case 'fixed64':
    case 'sfixed64': {
      writeVarint(buf, (field.number << 3) | 1);
      const ab = new ArrayBuffer(8);
      const dv = new DataView(ab);
      if (field.type === 'double') dv.setFloat64(0, Number(val) || 0, true);
      else if (field.type === 'fixed64') dv.setBigUint64(0, BigInt(Math.trunc(Number(val) || 0)), true);
      else dv.setBigInt64(0, BigInt(Math.trunc(Number(val) || 0)), true);
      for (const b of new Uint8Array(ab)) buf.push(b);
      break;
    }
    default: {
      if (schema.enums[field.type]) {
        const enumMap = schema.enums[field.type];
        const num =
          typeof val === 'string'
            ? (enumMap[val] ?? (Number(val) || 0))
            : Number(val) || 0;
        writeVarint(buf, (field.number << 3) | 0);
        writeVarint(buf, num);
      } else if (schema.messages[field.type] && typeof val === 'object') {
        const nested = encodeProtobufMessage(val as Record<string, unknown>, field.type, schema);
        writeVarint(buf, (field.number << 3) | 2);
        writeVarint(buf, nested.length);
        for (const b of nested) buf.push(b);
      }
      break;
    }
  }
}

export function encodeProtobufMessage(
  obj: Record<string, unknown>,
  messageName: string,
  schema: ParsedProtoSchema
): Uint8Array {
  const msg = schema.messages[messageName];
  if (!msg) return new Uint8Array(0);
  const buf: number[] = [];

  for (const field of msg.fields) {
    const val = obj[field.name];
    if (val === undefined || val === null) continue;
    if (field.repeated && Array.isArray(val)) {
      for (const item of val) {
        encodeFieldValue(buf, field, item, schema);
      }
    } else {
      encodeFieldValue(buf, field, val, schema);
    }
  }
  return new Uint8Array(buf);
}

export function wrapGrpcFrame(payload: Uint8Array): Uint8Array {
  const frame = new Uint8Array(5 + payload.length);
  frame[0] = 0; // uncompressed
  const dv = new DataView(frame.buffer);
  dv.setUint32(1, payload.length, false);
  frame.set(payload, 5);
  return frame;
}

export function unwrapGrpcFrame(frame: Uint8Array): Uint8Array {
  if (frame.length < 5) return new Uint8Array(0);
  const dv = new DataView(frame.buffer, frame.byteOffset, frame.byteLength);
  const len = dv.getUint32(1, false);
  return frame.slice(5, Math.min(frame.length, 5 + len));
}

export function unwrapGrpcFrames(buffer: Uint8Array): Uint8Array[] {
  const frames: Uint8Array[] = [];
  let offset = 0;
  while (offset + 5 <= buffer.length) {
    const dv = new DataView(buffer.buffer, buffer.byteOffset + offset, 5);
    const len = dv.getUint32(1, false);
    const end = offset + 5 + len;
    if (end > buffer.length) {
      if (offset + 5 < buffer.length) {
        frames.push(buffer.slice(offset + 5));
      }
      break;
    }
    frames.push(buffer.slice(offset + 5, end));
    offset = end;
  }
  return frames;
}

export function decodeProtobufMessage(
  bytes: Uint8Array,
  messageName: string,
  schema: ParsedProtoSchema
): Record<string, unknown> {
  const msg = schema.messages[messageName];
  const fieldByNum = new Map<number, ProtoField>();
  if (msg) {
    for (const f of msg.fields) fieldByNum.set(f.number, f);
  }
  const out: Record<string, unknown> = {};
  const dec = new TextDecoder('utf-8', { fatal: false });
  let pos = 0;

  while (pos < bytes.length) {
    const tag = readVarint(bytes, pos);
    pos = tag.next;
    const fieldNum = Number(tag.value >> 3n);
    const wireType = Number(tag.value & 7n);
    const field = fieldByNum.get(fieldNum);
    const key = field?.name || `field_${fieldNum}`;
    let decodedVal: unknown;

    if (wireType === 0) {
      const v = readVarint(bytes, pos);
      pos = v.next;
      if (field?.type === 'bool') {
        decodedVal = v.value !== 0n;
      } else if (field?.type === 'sint32' || field?.type === 'sint64') {
        const unzigzag = (v.value >> 1n) ^ -(v.value & 1n);
        decodedVal = Number(unzigzag);
      } else if (field && schema.enums[field.type]) {
        const num = Number(v.value);
        const match = Object.entries(schema.enums[field.type]).find(([, n]) => n === num);
        decodedVal = match ? match[0] : num;
      } else {
        decodedVal = Number(v.value);
      }
    } else if (wireType === 1) {
      if (pos + 8 > bytes.length) break;
      const dv = new DataView(bytes.buffer, bytes.byteOffset + pos, 8);
      decodedVal = field?.type === 'double' ? dv.getFloat64(0, true) : Number(dv.getBigInt64(0, true));
      pos += 8;
    } else if (wireType === 2) {
      const lenVar = readVarint(bytes, pos);
      pos = lenVar.next;
      const len = Number(lenVar.value);
      const slice = bytes.slice(pos, pos + len);
      pos += len;
      if (field && schema.messages[field.type]) {
        decodedVal = decodeProtobufMessage(slice, field.type, schema);
      } else if (field?.type === 'bytes') {
        let bin = '';
        for (const b of slice) bin += String.fromCharCode(b);
        decodedVal = btoa(bin);
      } else {
        decodedVal = dec.decode(slice);
      }
    } else if (wireType === 5) {
      if (pos + 4 > bytes.length) break;
      const dv = new DataView(bytes.buffer, bytes.byteOffset + pos, 4);
      decodedVal = field?.type === 'float' ? dv.getFloat32(0, true) : dv.getInt32(0, true);
      pos += 4;
    } else {
      break;
    }

    if (field?.repeated) {
      const prev = Array.isArray(out[key]) ? (out[key] as unknown[]) : [];
      out[key] = [...prev, decodedVal];
    } else if (key in out) {
      out[key] = Array.isArray(out[key]) ? [...(out[key] as unknown[]), decodedVal] : [out[key], decodedVal];
    } else {
      out[key] = decodedVal;
    }
  }

  return out;
}

export function uint8ToBase64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}

export function base64ToUint8(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export const GRPC_STATUS_LABELS: Record<number, string> = {
  0: 'OK',
  1: 'CANCELLED',
  2: 'UNKNOWN',
  3: 'INVALID_ARGUMENT',
  4: 'DEADLINE_EXCEEDED',
  5: 'NOT_FOUND',
  6: 'ALREADY_EXISTS',
  7: 'PERMISSION_DENIED',
  8: 'RESOURCE_EXHAUSTED',
  9: 'FAILED_PRECONDITION',
  10: 'ABORTED',
  11: 'OUT_OF_RANGE',
  12: 'UNIMPLEMENTED',
  13: 'INTERNAL',
  14: 'UNAVAILABLE',
  15: 'DATA_LOSS',
  16: 'UNAUTHENTICATED',
};
