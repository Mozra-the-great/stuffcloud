import { t, type MessageKey } from '../../i18n/tools/image-edit.ts';
import { turnAngle, type Orientation } from './geometry.ts';

/**
 * What the live region says after a turn or a flip: the action and where the picture stands now.
 * Pressing the same button twice always changes the orientation (a turn changes the angle, a flip
 * the mirror), so two presses in a row never give the same text, which some screen readers would
 * not read out again.
 */
export function turnStatus(action: MessageKey, orientation: Orientation): string {
  return `${t(action)} ${t(stateKey(orientation), { angle: turnAngle(orientation) })}`;
}

function stateKey(orientation: Orientation): MessageKey {
  const turned = orientation.turns !== 0;
  if (orientation.mirrored) {
    return turned ? 'imgedit.state.mirroredTurned' : 'imgedit.state.mirrored';
  }
  return turned ? 'imgedit.state.turned' : 'imgedit.state.original';
}
