// Folder icon style preference for Files explorer: Tinted (default) or Chevrons.
import { defineSetting } from '../settings/useFeatureSetting';

export type FolderStyle = 'tinted' | 'chevron';
export const FOLDER_STYLE = defineSetting<FolderStyle>(
  'files.folder_style',
  'tinted',
  (v) => (v === 'tinted' || v === 'chevron' ? v : undefined),
);
