import { serveWorker } from '@stuffcloud/tools';
import { bundle, type Bundle, type SiteFile } from './bundle.ts';

serveWorker<readonly SiteFile[], Bundle>((files, { progress }) => bundle(files, progress));
