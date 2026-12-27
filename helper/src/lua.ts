// SPDX-License-Identifier: GPL-3.0-or-later

/** A quoted Luau string holding exactly `text`. */
export function luaString(text: string): string {
  const escaped = text.replace(/[\\"\n\r\0]/g, c =>
    c === "\\" ? "\\\\" : c === '"' ? '\\"' : c === "\n" ? "\\n" : c === "\r" ? "\\r" : "\\000");
  return `"${escaped}"`;
}
