import { defineTool } from '../define.ts';

export default defineTool({
  id: 'pdf-to-images',
  category: 'pdf',
  nameKey: 'tool.pdf-to-images.name',
  descriptionKey: 'tool.pdf-to-images.description',
  keywordsKey: 'tool.pdf-to-images.keywords',
  sticker: 'img-convert',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 26, assetsKb: 845 },
  load: () => import('./Tool.svelte'),
});
