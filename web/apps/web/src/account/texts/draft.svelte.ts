import { tick } from 'svelte';
import { t, type TextsKey } from '../../i18n/pages/texts.ts';
import { fieldTexts, firstField, type Draft } from './linked.ts';

/** The form of a text: its title and files as somebody types them, and what is wrong with them (#51, #54). */

interface FormFile {
  name: string;
  language: string;
  content: string;
}

export class TextDraft {
  title = $state('');
  files = $state<FormFile[]>([]);
  #errors = $state.raw<Readonly<Record<string, TextsKey | undefined>>>({});

  constructor(draft: Draft) {
    this.load(draft);
  }

  load({ title, files }: Draft): void {
    this.title = title;
    this.files = files.map(({ name, language, content }) => ({ name, language, content }));
    this.#errors = {};
  }

  /** As it is now. */
  get plain(): Draft {
    const { title, files } = $state.snapshot({ title: this.title, files: this.files });
    return { title, files };
  }

  errorOf(field: string): string {
    const key = this.#errors[field];
    return key === undefined ? '' : t(key);
  }

  edited(field: string): void {
    this.#errors = { ...this.#errors, [field]: undefined };
  }

  /** The first field that has to be filled in. */
  check(): string | undefined {
    const missing = this.files.flatMap(({ name }, index) =>
      name.trim() === '' ? [[`files/${String(index)}/name`, 'edit.nameMissing'] as const] : [],
    );
    this.#errors = Object.fromEntries(missing);
    return missing[0]?.[0];
  }

  /** Takes over what the server found wrong. `field`: where to go on; `text`: what no field can say. */
  refuse(fields: ReadonlyMap<string, string>): {
    readonly field: string | undefined;
    readonly text: TextsKey | undefined;
  } {
    this.#errors = fieldTexts(fields);
    const field = firstField(this.#errors, this.plain);
    return { field, text: field === undefined ? this.#errors['files'] : undefined };
  }

  async add(): Promise<void> {
    this.files.push({ name: '', language: '', content: '' });
    await tick();
    document
      .querySelector<HTMLElement>(`[name="files/${String(this.files.length - 1)}/name"]`)
      ?.focus();
  }

  async remove(index: number): Promise<void> {
    // They are named by their place, which changes.
    this.#errors = {};
    this.files.splice(index, 1);
    await tick();
  }
}
