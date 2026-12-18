// The chat turn rail (chat/TurnRailView.tsx). English only for now: a missing language shows English.
declare module '../index' {
  interface AreaKeys {
    'turnRail.nav': true;
    'turnRail.turn': true;
    'turnRail.previous': true;
    'turnRail.next': true;
    'turnRail.image': true;
  }
}

export const en = {
  'turnRail.nav': 'Conversation turns',
  'turnRail.turn': 'Turn {n}',
  'turnRail.previous': 'Previous turn',
  'turnRail.next': 'Next turn',
  'turnRail.image': 'Image',
};
