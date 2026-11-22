// What this browser remembers between visits (the last file open, whether
// the files are shown): conveniences only. Storage can be missing, full or
// refused (a private window, blocked site data); then nothing is
// remembered and everything else works.

const PREFIX = "panda:";

export function recall(key: string): string | null {
  try {
    return window.localStorage.getItem(PREFIX + key);
  } catch {
    return null;
  }
}

export function remember(key: string, value: string): void {
  try {
    window.localStorage.setItem(PREFIX + key, value);
  } catch {
    // not remembered: a convenience lost, nothing else
  }
}
