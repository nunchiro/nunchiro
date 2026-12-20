import type { T } from './Board';
import { keyOf, type Card, type LaneKey } from './model';
import { lanes, type Lane } from './tasks';

function missions(cards: Card[], all: Card[]) {
  const index = new Map(all.filter(c => c.source === 'item').map(c => [c.id, c]));
  const parents = new Set(all.flatMap(c => c.parent ? [c.parent] : []));
  const groups = new Map<string, Lane>();
  const rest: Card[] = [];
  for (const card of cards) {
    if (card.source !== 'item' || (!card.parent && !parents.has(card.id))) {
      rest.push(card);
      continue;
    }
    let root = card;
    const seen = new Set<string>();
    while (root.parent && !seen.has(root.id)) {
      seen.add(root.id);
      const parent = index.get(root.parent);
      if (!parent) break;
      root = parent;
    }
    const id = root.parent ?? root.id;
    const lane = groups.get(id) ?? { key: `mission:${id}`, kind: 'group', name: root.parent ?? root.title, cards: [] as Card[] };
    lane.cards.push(card);
    groups.set(id, lane);
  }
  return { groups: [...groups.values()], rest };
}

export function missionLanes(cards: Card[], all: Card[], fallback: LaneKey) {
  const { groups, rest } = missions(cards, all);
  return [...groups, ...lanes(rest, fallback)];
}

export function MissionStrip({ t, cards, all, select }: { t: T; cards: Card[]; all: Card[]; select: (key: string) => void }) {
  const { groups } = missions(cards.filter(c => c.item_status !== 'done' && c.item_status !== 'dropped'), all);
  if (!groups.length) return null;
  return <nav className="missions" aria-label={t('board.brief.missions')}>
    <strong>{t('board.brief.missions')}</strong>
    {groups.map(lane => <button key={lane.key} type="button" onClick={() => select(keyOf(all.find(c => c.source === 'item' && lane.key === `mission:${c.id}`) ?? lane.cards[0]))}>
      {lane.name} · {lane.cards.length}
    </button>)}
  </nav>;
}
