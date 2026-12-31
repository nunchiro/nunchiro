// The chat turn rail (chat/TurnRailView.tsx). English only for now: a missing language shows English.
declare module '../index' {
  interface AreaKeys extends Record<keyof typeof en, true> {}
}

export const en = {
  'turnRail.nav': 'Conversation turns',
  'turnRail.turn': 'Turn {n}',
  'turnRail.previous': 'Previous turn',
  'turnRail.next': 'Next turn',
  'turnRail.image': 'Image',
};
