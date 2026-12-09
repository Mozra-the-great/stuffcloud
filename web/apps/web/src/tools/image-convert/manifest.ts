import { defineTool } from '../define.ts';

export default defineTool({
  id: 'image-convert',
  category: 'image',
  nameKey: 'tool.image-convert.name',
  descriptionKey: 'tool.image-convert.description',
  keywordsKey: 'tool.image-convert.keywords',
  sticker: 'img-convert',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 20, assetsKb: 5 },
  load: () => import('./Tool.svelte'),
});
