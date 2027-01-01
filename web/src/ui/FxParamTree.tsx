import { useState } from 'preact/hooks';
import type { ReaperFxParam } from '../protocol';

export interface ParamLeaf {
  label: string;
  param: ReaperFxParam;
}

export interface ParamGroup {
  name: string;
  path: string;
  subgroups: ParamGroup[];
  items: ParamLeaf[];
  count: number;
}

function tokenize(name: string): string[] {
  return name.trim().split(/[\s:/-]+/).filter(Boolean);
}

interface BuildNode {
  token: string;
  children: Map<string, BuildNode>;
  direct: { tokens: string[]; param: ReaperFxParam }[];
}

function compress(node: BuildNode, prefix: string[]): ParamGroup {
  const path = prefix.join(' ');
  const subgroups: ParamGroup[] = [];
  const items: ParamLeaf[] = node.direct.map(entry => ({
    label: entry.tokens.join(' ') || entry.param.name,
    param: entry.param,
  }));

  for (const child of node.children.values()) {
    const childTotal = countNode(child);
    if (childTotal < 2) {
      flatten(child, [child.token], items);
      continue;
    }
    // Collapse single-child chains so "Roses" -> "Amp" becomes "Roses Amp".
    let cur = child;
    const chain = [child.token];
    while (cur.direct.length === 0) {
      const multi = [...cur.children.values()].filter(c => countNode(c) >= 2);
      const single = [...cur.children.values()].filter(c => countNode(c) < 2);
      if (multi.length === 1 && single.length === 0) {
        cur = multi[0];
        chain.push(cur.token);
      } else {
        break;
      }
    }
    subgroups.push(compress(cur, [...prefix, ...chain]));
  }

  const count = items.length + subgroups.reduce((sum, g) => sum + g.count, 0);
  const name = prefix.length > 0 ? prefix.join(' ') : '';
  return { name, path, subgroups, items, count };
}

function countNode(node: BuildNode): number {
  let total = node.direct.length;
  for (const child of node.children.values()) total += countNode(child);
  return total;
}

function flatten(node: BuildNode, prefix: string[], out: ParamLeaf[]) {
  for (const entry of node.direct) {
    out.push({ label: [...prefix, ...entry.tokens].join(' ') || entry.param.name, param: entry.param });
  }
  for (const child of node.children.values()) {
    flatten(child, [...prefix, child.token], out);
  }
}

export function groupFxParams(params: readonly ReaperFxParam[]): { groups: ParamGroup[]; ungrouped: ParamLeaf[] } {
  const root: BuildNode = { token: '', children: new Map(), direct: [] };
  for (const param of params) {
    const tokens = tokenize(param.name);
    if (tokens.length === 0) continue;
    if (tokens.length === 1) {
      root.direct.push({ tokens, param });
      continue;
    }
    let cur = root;
    // Leave the final token as the leaf label so parent groups only own shared prefixes.
    for (let i = 0; i < tokens.length - 1; i++) {
      const tok = tokens[i];
      const key = tok.toLowerCase();
      let next = cur.children.get(key);
      if (!next) {
        next = { token: tok, children: new Map(), direct: [] };
        cur.children.set(key, next);
      }
      cur = next;
    }
    cur.direct.push({ tokens: [tokens[tokens.length - 1]], param });
  }

  const groups: ParamGroup[] = [];
  const ungrouped: ParamLeaf[] = root.direct.map(entry => ({ label: entry.param.name, param: entry.param }));

  for (const child of root.children.values()) {
    if (countNode(child) < 2) {
      flatten(child, [child.token], ungrouped);
      continue;
    }
    let cur = child;
    const chain = [child.token];
    while (cur.direct.length === 0) {
      const multi = [...cur.children.values()].filter(c => countNode(c) >= 2);
      const single = [...cur.children.values()].filter(c => countNode(c) < 2);
      if (multi.length === 1 && single.length === 0) {
        cur = multi[0];
        chain.push(cur.token);
      } else {
        break;
      }
    }
    const built = compress(cur, chain);
    groups.push({ ...built, name: chain.join(' ') });
  }

  return { groups, ungrouped };
}

function ParamSlider({ fxIndex, label, param, locked, onChange }: {
  fxIndex: number;
  label: string;
  param: ReaperFxParam;
  locked: boolean;
  onChange(index: number, value: number): void;
}) {
  return (
    <div class="inspector-param-row">
      <div class="inspector-param-head">
        <label htmlFor={`fx-param-${fxIndex}-${param.index}`} title={param.name}>{label}</label>
        <span class="inspector-param-val">{param.display}</span>
      </div>
      <input
        id={`fx-param-${fxIndex}-${param.index}`}
        type="range"
        class="inspector-slider"
        min={0}
        max={1}
        step={0.001}
        value={param.value}
        disabled={locked}
        aria-label={param.name}
        aria-valuetext={param.display}
        onInput={event => onChange(param.index, event.currentTarget.valueAsNumber)}
      />
    </div>
  );
}

function GroupNode({
  group,
  prefixLen,
  fxIndex,
  locked,
  forceOpen,
  openMap,
  toggle,
  onChange,
}: {
  group: ParamGroup;
  prefixLen: number;
  fxIndex: number;
  locked: boolean;
  forceOpen: boolean;
  openMap: Set<string>;
  toggle(path: string): void;
  onChange(index: number, value: number): void;
}) {
  const isOpen = forceOpen || openMap.has(group.path);
  const displayName = prefixLen > 0 ? group.name.slice(prefixLen).trim() || group.name : group.name;
  return (
    <div class="param-group">
      <button
        type="button"
        class="param-group-head"
        aria-expanded={isOpen}
        onClick={() => toggle(group.path)}
      >
        <span class="param-group-chevron" aria-hidden="true">{isOpen ? '\u25be' : '\u25b8'}</span>
        <span class="param-group-title">{displayName}</span>
        <span class="param-group-count">{group.count}</span>
      </button>
      {isOpen && (
        <div class="param-group-body">
          {group.items.map(item => (
            <ParamSlider key={item.param.index} fxIndex={fxIndex} label={item.label} param={item.param} locked={locked} onChange={onChange} />
          ))}
          {group.subgroups.map(sub => (
            <GroupNode
              key={sub.path}
              group={{ ...sub, name: sub.path.slice(group.path.length).trim() || sub.path }}
              prefixLen={0}
              fxIndex={fxIndex}
              locked={locked}
              forceOpen={forceOpen}
              openMap={openMap}
              toggle={toggle}
              onChange={onChange}
            />
          ))}
        </div>
      )}
    </div>
  );
}

export function FxParamTree({
  fxIndex,
  params,
  query,
  locked,
  onChange,
}: {
  fxIndex: number;
  params: readonly ReaperFxParam[];
  query: string;
  locked: boolean;
  onChange(index: number, value: number): void;
}) {
  const { groups, ungrouped } = groupFxParams(params);
  const autoOpen = query.trim().length > 0 || params.length <= 24;
  const [openPaths, setOpenPaths] = useState<string[]>([]);
  const openSet = new Set(openPaths);

  const toggle = (path: string) => {
    setOpenPaths(prev => (prev.includes(path) ? prev.filter(p => p !== path) : [...prev, path]));
  };

  if (groups.length === 0) {
    return (
      <div class="inspector-param-list">
        {ungrouped.map(item => (
          <ParamSlider key={item.param.index} fxIndex={fxIndex} label={item.label} param={item.param} locked={locked} onChange={onChange} />
        ))}
      </div>
    );
  }

  return (
    <div class="inspector-param-list param-tree">
      {groups.map(group => (
        <GroupNode
          key={group.path}
          group={group}
          prefixLen={0}
          fxIndex={fxIndex}
          locked={locked}
          forceOpen={autoOpen}
          openMap={openSet}
          toggle={toggle}
          onChange={onChange}
        />
      ))}
      {ungrouped.length > 0 && (
        <GroupNode
          group={{ name: 'Other', path: '__other__', subgroups: [], items: ungrouped, count: ungrouped.length }}
          prefixLen={0}
          fxIndex={fxIndex}
          locked={locked}
          forceOpen={autoOpen}
          openMap={openSet}
          toggle={toggle}
          onChange={onChange}
        />
      )}
    </div>
  );
}
