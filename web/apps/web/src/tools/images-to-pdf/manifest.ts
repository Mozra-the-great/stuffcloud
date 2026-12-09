import { defineTool } from '../define.ts';

export default defineTool({
  id: 'images-to-pdf',
  category: 'pdf',
  nameKey: 'tool.images-to-pdf.name',
  descriptionKey: 'tool.images-to-pdf.description',
  keywordsKey: 'tool.images-to-pdf.keywords',
  sticker: 'img-convert',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 26, assetsKb: 176 },
  load: () => import('./Tool.svelte'),
});
