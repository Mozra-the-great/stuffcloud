import { defineTool } from '../define.ts';

export default defineTool({
  id: 'image-edit',
  category: 'image',
  nameKey: 'tool.image-edit.name',
  descriptionKey: 'tool.image-edit.description',
  keywordsKey: 'tool.image-edit.keywords',
  sticker: 'img-resize',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 33, assetsKb: 6 },
  load: () => import('./Tool.svelte'),
});
