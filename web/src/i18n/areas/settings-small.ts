// Ticket 354: small Settings answers that used to be silent (a refused port, agents.toml not written yet).
// Ticket 991 Q6-11: the name of one paired browser's Revoke button (the row was an article with the name before).
declare module '../index' {
  interface AreaKeys {
    'settingsSmall.noAgentsFile': true;
  }
}

export const en = {
  'settingsSmall.noAgentsFile': "agents.toml is not there yet: it is written when the first agent is added. The path above can be copied.",
};

export const ko = {
  'settingsSmall.noAgentsFile': "agents.toml 파일이 아직 없습니다. 첫 에이전트를 추가하면 만들어집니다. 위의 경로는 복사할 수 있습니다.",
};

export const ja = {
  'settingsSmall.noAgentsFile': "agents.toml はまだありません。最初のエージェントを追加すると作成されます。上のパスはコピーできます。",
};

export const zhHans = {
  'settingsSmall.noAgentsFile': "agents.toml 尚不存在：添加第一个代理时会写入。上面的路径可以复制。",
};

export const zhHant = {
  'settingsSmall.noAgentsFile': "agents.toml 尚不存在：新增第一個代理時會寫入。上方的路徑可以複製。",
};

export const es = {
  'settingsSmall.noAgentsFile': "agents.toml aún no existe: se escribe al añadir el primer agente. La ruta de arriba se puede copiar.",
};

export const fr = {
  'settingsSmall.noAgentsFile': "agents.toml n’existe pas encore : il est écrit à l’ajout du premier agent. Le chemin ci-dessus peut être copié.",
};

export const pt = {
  'settingsSmall.noAgentsFile': "O agents.toml ainda não existe: ele é gravado quando o primeiro agente é adicionado. O caminho acima pode ser copiado.",
};
