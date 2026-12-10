import { defineTool } from '../define.ts';

export default defineTool({
  id: 'image-pixelate',
  category: 'image',
  nameKey: 'tool.image-pixelate.name',
  descriptionKey: 'tool.image-pixelate.description',
  keywordsKey: 'tool.image-pixelate.keywords',
  sticker: 'img-pixel',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 26, assetsKb: 7 },
  load: () => import('./Tool.svelte'),
});
