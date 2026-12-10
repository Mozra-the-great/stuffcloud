import { defineTool } from '../define.ts';

export default defineTool({
  id: 'pdf-compress',
  category: 'pdf',
  nameKey: 'tool.pdf-compress.name',
  descriptionKey: 'tool.pdf-compress.description',
  keywordsKey: 'tool.pdf-compress.keywords',
  sticker: 'pdf-compress',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 22, assetsKb: 179 },
  load: () => import('./Tool.svelte'),
});
