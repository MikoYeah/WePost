import type { InstalledPlugin, TreeNode } from '../types';

export interface ResolvedPluginInheritance {
  effectiveUrl: string;
  inheritedUrl?: string;
  inheritedUrlSource?: string;
  effectivePayload: Record<string, unknown>;
  inheritedJarPaths: string[];
  inheritedJarSource?: string;
}

function toStringArray(val: unknown): string[] {
  if (!Array.isArray(val)) return [];
  return val.map((v) => String(v).trim()).filter(Boolean);
}

/**
 * Walks up the parentId chain (request -> folder -> parent folder -> collection)
 * to inherit folder/collection-level plugin defaults (e.g. jarPaths, url)
 * and falls back to plugin global presetJarPaths when neither request nor ancestors set jarPaths.
 */
export function resolvePluginInheritance(
  node: TreeNode,
  nodes: TreeNode[],
  plugin?: InstalledPlugin
): ResolvedPluginInheritance {
  const byId = new Map<string, TreeNode>();
  for (const n of nodes) byId.set(n.id, n);

  const ancestors: TreeNode[] = [];
  let curParentId = node.parentId;
  const seen = new Set<string>([node.id]);
  while (curParentId && !seen.has(curParentId)) {
    seen.add(curParentId);
    const parent = byId.get(curParentId);
    if (!parent) break;
    ancestors.push(parent);
    curParentId = parent.parentId;
  }

  let inheritedUrl: string | undefined;
  let inheritedUrlSource: string | undefined;
  let inheritedJarPaths: string[] = [];
  let inheritedJarSource: string | undefined;
  const mergedAncestorPayload: Record<string, unknown> = {};

  // Nearest ancestor wins
  for (const anc of ancestors) {
    if (anc.type === 'request') continue;
    if (!inheritedUrl && anc.url?.trim()) {
      inheritedUrl = anc.url.trim();
      inheritedUrlSource = anc.name;
    }
    const ancPayload =
      anc.pluginPayload && typeof anc.pluginPayload === 'object' ? anc.pluginPayload : null;
    if (ancPayload) {
      for (const [k, v] of Object.entries(ancPayload)) {
        if (k === 'jarPaths') continue;
        if (mergedAncestorPayload[k] === undefined && v !== undefined && v !== '') {
          mergedAncestorPayload[k] = v;
        }
      }
      if (inheritedJarPaths.length === 0) {
        const jars = toStringArray(ancPayload.jarPaths);
        if (jars.length > 0) {
          inheritedJarPaths = jars;
          inheritedJarSource = anc.name;
        }
      }
    }
  }

  // Final fallback for jarPaths: plugin global presetJarPaths
  if (inheritedJarPaths.length === 0 && plugin?.config?.presetJarPaths) {
    const preset = toStringArray(plugin.config.presetJarPaths);
    if (preset.length > 0) {
      inheritedJarPaths = preset;
      inheritedJarSource = plugin.manifest.name;
    }
  }

  const ownPayload =
    node.pluginPayload && typeof node.pluginPayload === 'object' ? node.pluginPayload : {};
  const ownJars = toStringArray(ownPayload.jarPaths);

  const effectivePayload: Record<string, unknown> = {
    ...mergedAncestorPayload,
    ...ownPayload,
  };
  if (ownJars.length > 0) {
    effectivePayload.jarPaths = ownJars;
  } else if (inheritedJarPaths.length > 0) {
    effectivePayload.jarPaths = inheritedJarPaths;
  }

  const effectiveUrl = node.url?.trim() ? node.url : inheritedUrl || '';

  return {
    effectiveUrl,
    inheritedUrl,
    inheritedUrlSource,
    effectivePayload,
    inheritedJarPaths,
    inheritedJarSource,
  };
}
