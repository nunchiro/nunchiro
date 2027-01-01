// Team links now open the Board filtered to that project (or All projects for Home).
import { openBoardForProject } from '../board/useBoardRail';

export const showTeamTab = (folder: string) => openBoardForProject(folder || null);
export const teamToTab = (place: string, _folder: string) => openBoardForProject(place || null);
