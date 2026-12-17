import type { EnvConfig } from '../types';
import { resolveTemplate } from './format';

export const GRAPHQL_INTROSPECTION_QUERY = `query WePostIntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    types {
      kind
      name
      description
      fields(includeDeprecated: false) {
        name
        description
        args {
          name
          type {
            kind
            name
            ofType {
              kind
              name
              ofType {
                kind
                name
                ofType { kind name }
              }
            }
          }
        }
        type {
          kind
          name
          ofType {
            kind
            name
            ofType {
              kind
              name
              ofType { kind name }
            }
          }
        }
      }
    }
  }
}`;

interface RawTypeRef {
  kind: string;
  name?: string | null;
  ofType?: RawTypeRef | null;
}

interface RawField {
  name: string;
  description?: string | null;
  args?: { name: string; type: RawTypeRef }[];
  type: RawTypeRef;
}

interface RawSchemaType {
  kind: string;
  name: string;
  description?: string | null;
  fields?: RawField[] | null;
}

export interface GqlArgInfo {
  name: string;
  typeText: string;
}

export interface GqlFieldInfo {
  name: string;
  description?: string;
  args: GqlArgInfo[];
  returnTypeText: string;
  namedReturnType: string;
}

export interface GqlTypeInfo {
  name: string;
  kind: string;
  description?: string;
  fields: GqlFieldInfo[];
}

export interface ParsedGraphqlSchema {
  queries: GqlFieldInfo[];
  mutations: GqlFieldInfo[];
  types: GqlTypeInfo[];
}

function formatTypeRef(ref: RawTypeRef | null | undefined): string {
  if (!ref) return 'Unknown';
  if (ref.kind === 'NON_NULL') return `${formatTypeRef(ref.ofType)}!`;
  if (ref.kind === 'LIST') return `[${formatTypeRef(ref.ofType)}]`;
  return ref.name || 'Unknown';
}

function unwrapNamedType(ref: RawTypeRef | null | undefined): string {
  let cur = ref;
  while (cur) {
    if (cur.name) return cur.name;
    cur = cur.ofType;
  }
  return '';
}

function mapField(f: RawField): GqlFieldInfo {
  return {
    name: f.name,
    description: f.description || undefined,
    args: (f.args || []).map((a) => ({
      name: a.name,
      typeText: formatTypeRef(a.type),
    })),
    returnTypeText: formatTypeRef(f.type),
    namedReturnType: unwrapNamedType(f.type),
  };
}

export function parseIntrospectionSchema(rawJson: string): ParsedGraphqlSchema | null {
  try {
    const parsed = JSON.parse(rawJson) as {
      data?: {
        __schema?: {
          queryType?: { name?: string | null } | null;
          mutationType?: { name?: string | null } | null;
          types?: RawSchemaType[];
        };
      };
    };
    const schema = parsed?.data?.__schema;
    if (!schema || !Array.isArray(schema.types)) return null;

    const queryTypeName = schema.queryType?.name || 'Query';
    const mutationTypeName = schema.mutationType?.name || 'Mutation';
    const typeMap = new Map<string, RawSchemaType>();
    for (const t of schema.types) {
      if (t.name) typeMap.set(t.name, t);
    }

    const queries = (typeMap.get(queryTypeName)?.fields || []).map(mapField);
    const mutations = (typeMap.get(mutationTypeName)?.fields || []).map(mapField);

    const types: GqlTypeInfo[] = schema.types
      .filter(
        (t) =>
          t.name &&
          !t.name.startsWith('__') &&
          t.name !== queryTypeName &&
          t.name !== mutationTypeName &&
          t.kind === 'OBJECT' &&
          Array.isArray(t.fields) &&
          t.fields.length > 0
      )
      .map((t) => ({
        name: t.name,
        kind: t.kind,
        description: t.description || undefined,
        fields: (t.fields || []).map(mapField),
      }));

    return { queries, mutations, types };
  } catch {
    return null;
  }
}

export function buildGraphqlFieldStub(
  operation: 'query' | 'mutation',
  field: GqlFieldInfo,
  schema: ParsedGraphqlSchema
): string {
  const opHeader =
    field.args.length > 0
      ? `${operation} (${field.args.map((a) => `$${a.name}: ${a.typeText}`).join(', ')})`
      : operation;
  const argCall =
    field.args.length > 0
      ? `(${field.args.map((a) => `${a.name}: $${a.name}`).join(', ')})`
      : '';

  const returnObj = schema.types.find((t) => t.name === field.namedReturnType);
  if (returnObj && returnObj.fields.length > 0) {
    const scalarLike = returnObj.fields
      .filter((sf) => !schema.types.some((ot) => ot.name === sf.namedReturnType))
      .slice(0, 6);
    const picked = scalarLike.length > 0 ? scalarLike : returnObj.fields.slice(0, 4);
    const subFields = picked.map((sf) => `    ${sf.name}`).join('\n');
    return `${opHeader} {\n  ${field.name}${argCall} {\n${subFields}\n  }\n}`;
  }

  return `${opHeader} {\n  ${field.name}${argCall}\n}`;
}

export function buildGraphqlJsonBody(
  query: string | undefined,
  variablesRaw: string | undefined,
  env: EnvConfig
): string | null {
  const resolvedQuery = resolveTemplate(query || '', env).trim();
  if (!resolvedQuery) return null;

  const resolvedVars = resolveTemplate(variablesRaw || '', env).trim();
  if (resolvedVars) {
    try {
      const parsedVars = JSON.parse(resolvedVars);
      return JSON.stringify({ query: resolvedQuery, variables: parsedVars });
    } catch {
      return JSON.stringify({ query: resolvedQuery });
    }
  }
  return JSON.stringify({ query: resolvedQuery });
}
