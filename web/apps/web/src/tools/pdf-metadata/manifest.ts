import { defineTool } from '../define.ts';

export default defineTool({
  id: 'pdf-metadata',
  category: 'pdf',
  nameKey: 'tool.pdf-metadata.name',
  descriptionKey: 'tool.pdf-metadata.description',
  keywordsKey: 'tool.pdf-metadata.keywords',
  sticker: 'img-exif',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 23, assetsKb: 204 },
  load: () => import('./Tool.svelte'),
});
