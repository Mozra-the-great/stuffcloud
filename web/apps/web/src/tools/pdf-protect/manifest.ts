import { defineTool } from '../define.ts';

export default defineTool({
  id: 'pdf-protect',
  category: 'pdf',
  nameKey: 'tool.pdf-protect.name',
  descriptionKey: 'tool.pdf-protect.description',
  keywordsKey: 'tool.pdf-protect.keywords',
  sticker: 'pdf-protect',
  runsIn: 'client',
  fileContent: 'stays-in-browser',
  requires: ['worker'],
  budget: { scriptKb: 23, assetsKb: 528 },
  load: () => import('./Tool.svelte'),
});
