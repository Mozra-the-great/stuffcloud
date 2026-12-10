import { defineTool } from '../define.ts';

export default defineTool({
  id: 'image-background',
  category: 'image',
  nameKey: 'tool.image-background.name',
  descriptionKey: 'tool.image-background.description',
  keywordsKey: 'tool.image-background.keywords',
  sticker: 'img-background',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 23, assetsKb: 7904 },
  load: () => import('./Tool.svelte'),
});
