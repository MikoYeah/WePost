import type { KVItem, TreeNode } from '../types';
import type { ImportedCollectionResult } from './importers';

export interface ParsedWsdlOperation {
  id: string;
  name: string;
  serviceName: string;
  portName: string;
  endpointUrl: string;
  soapVersion: '1.1' | '1.2';
  soapAction: string;
  targetNamespace: string;
  inputMessageName?: string;
  outputMessageName?: string;
  documentation?: string;
  envelopeXml: string;
}

export interface ParsedWsdlResult {
  serviceName: string;
  targetNamespace: string;
  operations: ParsedWsdlOperation[];
}

function makeId(prefix: string): string {
  return `${prefix}_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
}

function stripPrefix(qname?: string | null): string {
  if (!qname) return '';
  const idx = qname.indexOf(':');
  return idx >= 0 ? qname.slice(idx + 1).trim() : qname.trim();
}

function childrenByLocalName(parent: Element | Document, localName: string): Element[] {
  const out: Element[] = [];
  const children = parent.children;
  for (let i = 0; i < children.length; i++) {
    const el = children[i];
    if (el.localName === localName) out.push(el);
  }
  return out;
}

function descendantsByLocalName(root: Element | Document, localName: string): Element[] {
  const out: Element[] = [];
  const all = root.getElementsByTagName('*');
  for (let i = 0; i < all.length; i++) {
    if (all[i].localName === localName) out.push(all[i]);
  }
  return out;
}

function sampleValueForXsdType(typeName: string): string {
  const t = stripPrefix(typeName).toLowerCase();
  switch (t) {
    case 'int':
    case 'integer':
    case 'long':
    case 'short':
    case 'byte':
    case 'unsignedint':
    case 'unsignedlong':
    case 'positiveinteger':
    case 'nonnegativeinteger':
      return '0';
    case 'float':
    case 'double':
    case 'decimal':
      return '0.0';
    case 'boolean':
      return 'false';
    case 'date':
      return '2026-01-01';
    case 'datetime':
      return '2026-01-01T00:00:00Z';
    case 'time':
      return '00:00:00';
    default:
      return '?';
  }
}

interface SchemaIndex {
  elements: Map<string, Element>;
  complexTypes: Map<string, Element>;
}

function buildSchemaIndex(doc: Document): SchemaIndex {
  const elements = new Map<string, Element>();
  const complexTypes = new Map<string, Element>();
  const schemas = descendantsByLocalName(doc, 'schema');
  for (const schema of schemas) {
    for (const el of childrenByLocalName(schema, 'element')) {
      const name = el.getAttribute('name');
      if (name) elements.set(name, el);
    }
    for (const ct of childrenByLocalName(schema, 'complexType')) {
      const name = ct.getAttribute('name');
      if (name) complexTypes.set(name, ct);
    }
  }
  return { elements, complexTypes };
}

function renderComplexTypeChildren(
  ctEl: Element,
  schema: SchemaIndex,
  prefix: string,
  indent: string,
  depth: number,
  visited: Set<string>
): string[] {
  if (depth > 4) return [];
  const lines: string[] = [];

  // Handle complexContent -> extension base
  for (const cc of childrenByLocalName(ctEl, 'complexContent')) {
    for (const ext of childrenByLocalName(cc, 'extension')) {
      const baseName = stripPrefix(ext.getAttribute('base'));
      if (baseName && !visited.has(baseName)) {
        const baseCt = schema.complexTypes.get(baseName);
        if (baseCt) {
          const nextVisited = new Set(visited);
          nextVisited.add(baseName);
          lines.push(...renderComplexTypeChildren(baseCt, schema, prefix, indent, depth + 1, nextVisited));
        }
      }
      lines.push(...renderComplexTypeChildren(ext, schema, prefix, indent, depth, visited));
    }
  }

  const containers = [
    ...childrenByLocalName(ctEl, 'sequence'),
    ...childrenByLocalName(ctEl, 'all'),
    ...childrenByLocalName(ctEl, 'choice'),
  ];
  for (const container of containers) {
    for (const childEl of childrenByLocalName(container, 'element')) {
      const ref = stripPrefix(childEl.getAttribute('ref'));
      const resolved = ref ? schema.elements.get(ref) || childEl : childEl;
      const childName = resolved.getAttribute('name') || ref;
      if (!childName) continue;
      lines.push(
        ...renderXsdElement(resolved, childName, schema, prefix, indent, depth + 1, visited)
      );
    }
  }
  return lines;
}

function renderXsdElement(
  el: Element,
  name: string,
  schema: SchemaIndex,
  prefix: string,
  indent: string,
  depth: number,
  visited: Set<string>
): string[] {
  const tag = prefix ? `${prefix}:${name}` : name;
  const inlineCt = childrenByLocalName(el, 'complexType')[0];
  if (inlineCt) {
    const inner = renderComplexTypeChildren(inlineCt, schema, prefix, `${indent}  `, depth, visited);
    if (inner.length > 0) {
      return [`${indent}<${tag}>`, ...inner, `${indent}</${tag}>`];
    }
    return [`${indent}<${tag}/>`];
  }

  const typeAttr = el.getAttribute('type');
  const typeLocal = stripPrefix(typeAttr);
  if (typeLocal && schema.complexTypes.has(typeLocal) && !visited.has(typeLocal) && depth <= 4) {
    const nextVisited = new Set(visited);
    nextVisited.add(typeLocal);
    const inner = renderComplexTypeChildren(
      schema.complexTypes.get(typeLocal)!,
      schema,
      prefix,
      `${indent}  `,
      depth,
      nextVisited
    );
    if (inner.length > 0) {
      return [`${indent}<${tag}>`, ...inner, `${indent}</${tag}>`];
    }
  }

  const sample = sampleValueForXsdType(typeLocal || 'string');
  return [`${indent}<${tag}>${sample}</${tag}>`];
}

function buildSoapEnvelope(
  soapVersion: '1.1' | '1.2',
  targetNamespace: string,
  opName: string,
  parts: { name: string; element?: string; type?: string }[],
  schema: SchemaIndex
): string {
  const envNs =
    soapVersion === '1.2'
      ? 'http://www.w3.org/2003/05/soap-envelope'
      : 'http://schemas.xmlsoap.org/soap/envelope/';
  const envPrefix = soapVersion === '1.2' ? 'soap12' : 'soapenv';
  const tnsAttr = targetNamespace ? ` xmlns:tns="${targetNamespace}"` : '';
  const bodyPrefix = targetNamespace ? 'tns' : '';

  const bodyLines: string[] = [];

  if (parts.length === 1 && parts[0].element) {
    const elemName = stripPrefix(parts[0].element);
    const xsdEl = schema.elements.get(elemName);
    if (xsdEl) {
      bodyLines.push(
        ...renderXsdElement(xsdEl, elemName, schema, bodyPrefix, '    ', 0, new Set())
      );
    } else {
      const tag = bodyPrefix ? `${bodyPrefix}:${elemName}` : elemName;
      bodyLines.push(`    <${tag}>`, `      <!-- parameters -->`, `    </${tag}>`);
    }
  } else if (parts.length > 0) {
    const opTag = bodyPrefix ? `${bodyPrefix}:${opName}` : opName;
    bodyLines.push(`    <${opTag}>`);
    for (const p of parts) {
      if (p.element) {
        const elemName = stripPrefix(p.element);
        const xsdEl = schema.elements.get(elemName);
        if (xsdEl) {
          bodyLines.push(
            ...renderXsdElement(xsdEl, elemName, schema, bodyPrefix, '      ', 1, new Set())
          );
          continue;
        }
      }
      const pName = p.name || 'arg0';
      const val = sampleValueForXsdType(p.type || 'string');
      bodyLines.push(`      <${pName}>${val}</${pName}>`);
    }
    bodyLines.push(`    </${opTag}>`);
  } else {
    const opTag = bodyPrefix ? `${bodyPrefix}:${opName}` : opName;
    bodyLines.push(`    <${opTag}/>`);
  }

  return [
    `<?xml version="1.0" encoding="utf-8"?>`,
    `<${envPrefix}:Envelope xmlns:${envPrefix}="${envNs}"${tnsAttr}>`,
    `  <${envPrefix}:Header/>`,
    `  <${envPrefix}:Body>`,
    ...bodyLines,
    `  </${envPrefix}:Body>`,
    `</${envPrefix}:Envelope>`,
  ].join('\n');
}

export function looksLikeWsdl(rawText: string): boolean {
  const head = rawText.trim().slice(0, 4000);
  if (!head.startsWith('<')) return false;
  return (
    /schemas\.xmlsoap\.org\/wsdl/i.test(head) ||
    /w3\.org\/ns\/wsdl/i.test(head) ||
    /<(?:[a-zA-Z0-9_-]+:)?definitions\b/i.test(head) ||
    /<(?:[a-zA-Z0-9_-]+:)?description\b[^>]*wsdl/i.test(head)
  );
}

export function parseWsdlXml(rawText: string, sourceUrl?: string): ParsedWsdlResult | null {
  if (!looksLikeWsdl(rawText)) return null;

  const parser = new DOMParser();
  const doc = parser.parseFromString(rawText, 'application/xml');
  if (doc.getElementsByTagName('parsererror').length > 0) {
    return null;
  }

  const root = doc.documentElement;
  if (!root) return null;

  const targetNamespace = root.getAttribute('targetNamespace') || '';
  const fallbackEndpoint = sourceUrl ? sourceUrl.replace(/\?wsdl$/i, '') : '';
  const schema = buildSchemaIndex(doc);

  // Index messages -> parts
  const messageMap = new Map<string, { name: string; element?: string; type?: string }[]>();
  for (const msg of childrenByLocalName(root, 'message')) {
    const mName = msg.getAttribute('name');
    if (!mName) continue;
    const parts = childrenByLocalName(msg, 'part').map((p) => ({
      name: p.getAttribute('name') || '',
      element: p.getAttribute('element') || undefined,
      type: p.getAttribute('type') || undefined,
    }));
    messageMap.set(mName, parts);
  }

  // Index portTypes -> operations -> input/output message & docs
  const portTypeMap = new Map<
    string,
    Map<string, { inputMsg?: string; outputMsg?: string; doc?: string }>
  >();
  for (const pt of childrenByLocalName(root, 'portType')) {
    const ptName = pt.getAttribute('name');
    if (!ptName) continue;
    const ops = new Map<string, { inputMsg?: string; outputMsg?: string; doc?: string }>();
    for (const op of childrenByLocalName(pt, 'operation')) {
      const opName = op.getAttribute('name');
      if (!opName) continue;
      const inputEl = childrenByLocalName(op, 'input')[0];
      const outputEl = childrenByLocalName(op, 'output')[0];
      const docEl = childrenByLocalName(op, 'documentation')[0];
      ops.set(opName, {
        inputMsg: stripPrefix(inputEl?.getAttribute('message')),
        outputMsg: stripPrefix(outputEl?.getAttribute('message')),
        doc: docEl?.textContent?.trim() || undefined,
      });
    }
    portTypeMap.set(ptName, ops);
  }

  // Index bindings -> { portType, soapVersion, operations: Map<opName, soapAction> }
  interface BindingInfo {
    name: string;
    portType: string;
    soapVersion: '1.1' | '1.2';
    operations: { name: string; soapAction: string }[];
  }
  const bindingMap = new Map<string, BindingInfo>();
  for (const b of childrenByLocalName(root, 'binding')) {
    const bName = b.getAttribute('name');
    if (!bName) continue;
    const portType = stripPrefix(b.getAttribute('type'));
    let soapVersion: '1.1' | '1.2' = '1.1';
    let isHttpBinding = false;

    for (let i = 0; i < b.children.length; i++) {
      const child = b.children[i];
      if (child.localName === 'binding') {
        const ns = child.namespaceURI || '';
        if (ns.includes('soap12')) soapVersion = '1.2';
        else if (ns.includes('http') && !ns.includes('soap')) isHttpBinding = true;
      }
    }
    if (isHttpBinding) continue;

    const operations: { name: string; soapAction: string }[] = [];
    for (const op of childrenByLocalName(b, 'operation')) {
      const opName = op.getAttribute('name');
      if (!opName) continue;
      let soapAction = '';
      for (let i = 0; i < op.children.length; i++) {
        const child = op.children[i];
        if (child.localName === 'operation') {
          soapAction = child.getAttribute('soapAction') || '';
          if ((child.namespaceURI || '').includes('soap12')) {
            soapVersion = '1.2';
          }
        }
      }
      operations.push({ name: opName, soapAction });
    }
    bindingMap.set(bName, { name: bName, portType, soapVersion, operations });
  }

  const operations: ParsedWsdlOperation[] = [];
  let topServiceName = root.getAttribute('name') || '';

  // WSDL 1.1 services -> ports
  const services = childrenByLocalName(root, 'service');
  for (const svc of services) {
    const svcName = svc.getAttribute('name') || topServiceName || 'SOAP Service';
    if (!topServiceName) topServiceName = svcName;

    for (const port of childrenByLocalName(svc, 'port')) {
      const portName = port.getAttribute('name') || 'DefaultPort';
      const bindingName = stripPrefix(port.getAttribute('binding'));
      const binding = bindingMap.get(bindingName);
      if (!binding) continue;

      let endpointUrl = fallbackEndpoint;
      let soapVersion = binding.soapVersion;
      for (let i = 0; i < port.children.length; i++) {
        const child = port.children[i];
        if (child.localName === 'address') {
          const loc = child.getAttribute('location');
          if (loc) endpointUrl = loc.trim();
          if ((child.namespaceURI || '').includes('soap12')) soapVersion = '1.2';
        }
      }

      const ptOps = portTypeMap.get(binding.portType);
      for (const bOp of binding.operations) {
        const ptInfo = ptOps?.get(bOp.name);
        const parts = ptInfo?.inputMsg ? messageMap.get(ptInfo.inputMsg) || [] : [];
        const envelopeXml = buildSoapEnvelope(
          soapVersion,
          targetNamespace,
          bOp.name,
          parts,
          schema
        );
        operations.push({
          id: `${svcName}_${portName}_${bOp.name}_${operations.length}`,
          name: bOp.name,
          serviceName: svcName,
          portName,
          endpointUrl,
          soapVersion,
          soapAction: bOp.soapAction,
          targetNamespace,
          inputMessageName: ptInfo?.inputMsg,
          outputMessageName: ptInfo?.outputMsg,
          documentation: ptInfo?.doc,
          envelopeXml,
        });
      }
    }

    // WSDL 2.0 endpoints
    for (const ep of childrenByLocalName(svc, 'endpoint')) {
      const portName = ep.getAttribute('name') || 'Endpoint';
      const endpointUrl = ep.getAttribute('address') || fallbackEndpoint;
      const iface = childrenByLocalName(root, 'interface')[0];
      if (!iface) continue;
      for (const op of childrenByLocalName(iface, 'operation')) {
        const opName = op.getAttribute('name');
        if (!opName) continue;
        const inputEl = childrenByLocalName(op, 'input')[0];
        const elemAttr = inputEl?.getAttribute('element') || undefined;
        const parts = elemAttr ? [{ name: opName, element: elemAttr }] : [];
        const envelopeXml = buildSoapEnvelope('1.2', targetNamespace, opName, parts, schema);
        operations.push({
          id: `${svcName}_${portName}_${opName}_${operations.length}`,
          name: opName,
          serviceName: svcName,
          portName,
          endpointUrl,
          soapVersion: '1.2',
          soapAction: '',
          targetNamespace,
          documentation: childrenByLocalName(op, 'documentation')[0]?.textContent?.trim(),
          envelopeXml,
        });
      }
    }
  }

  // Fallback if WSDL defines portTypes/bindings without <service>
  if (operations.length === 0) {
    for (const binding of bindingMap.values()) {
      const ptOps = portTypeMap.get(binding.portType);
      for (const bOp of binding.operations) {
        const ptInfo = ptOps?.get(bOp.name);
        const parts = ptInfo?.inputMsg ? messageMap.get(ptInfo.inputMsg) || [] : [];
        operations.push({
          id: `${binding.name}_${bOp.name}_${operations.length}`,
          name: bOp.name,
          serviceName: topServiceName || binding.name,
          portName: binding.name,
          endpointUrl: fallbackEndpoint,
          soapVersion: binding.soapVersion,
          soapAction: bOp.soapAction,
          targetNamespace,
          inputMessageName: ptInfo?.inputMsg,
          outputMessageName: ptInfo?.outputMsg,
          documentation: ptInfo?.doc,
          envelopeXml: buildSoapEnvelope(
            binding.soapVersion,
            targetNamespace,
            bOp.name,
            parts,
            schema
          ),
        });
      }
    }
  }

  if (operations.length === 0) return null;

  return {
    serviceName: topServiceName || 'WSDL Service',
    targetNamespace,
    operations,
  };
}

export function buildWsdlCollection(
  parsed: ParsedWsdlResult,
  selectedIds?: Set<string>,
  overrideName?: string
): ImportedCollectionResult {
  const chosen = selectedIds
    ? parsed.operations.filter((o) => selectedIds.has(o.id))
    : parsed.operations;
  const colId = makeId('col');
  const collectionName = overrideName?.trim() || parsed.serviceName || 'WSDL Service';
  const nodes: TreeNode[] = [
    {
      id: colId,
      name: collectionName,
      type: 'collection',
      parentId: null,
    },
  ];

  const distinctPorts = new Set(chosen.map((o) => o.portName));
  const usePortFolders = distinctPorts.size > 1;
  const portFolderIds = new Map<string, string>();

  for (const op of chosen) {
    let parentId = colId;
    if (usePortFolders) {
      if (!portFolderIds.has(op.portName)) {
        const fid = makeId('fld');
        portFolderIds.set(op.portName, fid);
        nodes.push({
          id: fid,
          name: op.portName,
          type: 'folder',
          parentId: colId,
        });
      }
      parentId = portFolderIds.get(op.portName)!;
    }

    const headers: KVItem[] =
      op.soapVersion === '1.2'
        ? [
            {
              id: makeId('h'),
              key: 'Content-Type',
              value: op.soapAction
                ? `application/soap+xml; charset=utf-8; action="${op.soapAction}"`
                : 'application/soap+xml; charset=utf-8',
              enabled: true,
            },
          ]
        : [
            {
              id: makeId('h'),
              key: 'Content-Type',
              value: 'text/xml; charset=utf-8',
              enabled: true,
            },
            {
              id: makeId('h'),
              key: 'SOAPAction',
              value: op.soapAction ? `"${op.soapAction}"` : '""',
              enabled: true,
            },
          ];

    const docParts: string[] = [
      `# ${op.name}`,
      '',
      `- **Protocol**: SOAP ${op.soapVersion}`,
      `- **Endpoint**: \`${op.endpointUrl || '(not specified)'}\``,
    ];
    if (op.soapAction) docParts.push(`- **SOAPAction**: \`${op.soapAction}\``);
    if (op.targetNamespace) docParts.push(`- **Namespace**: \`${op.targetNamespace}\``);
    if (op.inputMessageName) docParts.push(`- **Input Message**: \`${op.inputMessageName}\``);
    if (op.outputMessageName) docParts.push(`- **Output Message**: \`${op.outputMessageName}\``);
    if (op.documentation) docParts.push('', op.documentation);

    nodes.push({
      id: makeId('req'),
      name: op.name,
      type: 'request',
      parentId,
      method: 'POST',
      url: op.endpointUrl,
      params: [],
      headers,
      bodyType: 'text',
      body: op.envelopeXml,
      docs: docParts.join('\n'),
    });
  }

  return {
    format: 'wsdl',
    collectionName,
    nodes,
    requestCount: chosen.length,
  };
}

export function importWsdlSpec(
  rawText: string,
  fileName?: string,
  sourceUrl?: string
): ImportedCollectionResult | null {
  const parsed = parseWsdlXml(rawText, sourceUrl);
  if (!parsed) return null;
  const fallbackName = fileName?.replace(/\.(wsdl|xml)$/i, '').trim();
  return buildWsdlCollection(parsed, undefined, parsed.serviceName || fallbackName);
}
