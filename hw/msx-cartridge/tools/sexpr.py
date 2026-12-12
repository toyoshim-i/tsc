"""Minimal KiCad S-expression reader/writer.

Lists are Python lists, atoms are str. Quoted strings are kept as Q(str) so
they round-trip with their quotes; numbers and bare symbols stay plain str.
"""

import re


class Q(str):
    """A quoted string atom."""


_TOKEN = re.compile(r'\s*(?:(\()|(\))|"((?:[^"\\]|\\.)*)"|([^\s()"]+))', re.S)


def parse(text):
    stack = [[]]
    pos = 0
    n = len(text)
    while pos < n:
        m = _TOKEN.match(text, pos)
        if not m:
            if text[pos:].strip() == "":
                break
            raise ValueError(f"bad s-expression at {pos}: {text[pos:pos + 40]!r}")
        pos = m.end()
        if m.group(1):
            stack.append([])
        elif m.group(2):
            done = stack.pop()
            stack[-1].append(done)
        elif m.group(3) is not None:
            stack[-1].append(Q(m.group(3).replace('\\"', '"').replace("\\\\", "\\")))
        else:
            stack[-1].append(m.group(4))
    if len(stack) != 1 or len(stack[0]) != 1:
        raise ValueError("unbalanced s-expression")
    return stack[0][0]


def _atom(a):
    if isinstance(a, Q):
        return '"' + a.replace("\\", "\\\\").replace('"', '\\"') + '"'
    return str(a)


def dump(node, indent=0):
    """Serialize with one child list per line (KiCad accepts any whitespace)."""
    if not isinstance(node, list):
        return _atom(node)
    head = []
    tail = []
    for c in node:
        (tail if isinstance(c, list) or tail else head).append(c)
    s = "(" + " ".join(_atom(a) for a in head)
    simple = all(not isinstance(c, list) or not any(isinstance(g, list) for g in c) for c in tail)
    if tail and simple and len(tail) <= 4 and sum(len(dump(c)) for c in tail) < 100:
        return s + " " + " ".join(dump(c) for c in tail) + ")"
    for c in tail:
        s += "\n" + "\t" * (indent + 1) + (dump(c, indent + 1) if isinstance(c, list) else _atom(c))
    return s + ("\n" + "\t" * indent if tail else "") + ")"


def find(node, key):
    """First child list whose head is `key`."""
    for c in node:
        if isinstance(c, list) and c and c[0] == key:
            return c
    return None


def find_all(node, key):
    return [c for c in node if isinstance(c, list) and c and c[0] == key]


def remove_all(node, key):
    node[:] = [c for c in node if not (isinstance(c, list) and c and c[0] == key)]
