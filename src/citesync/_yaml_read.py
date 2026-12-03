"""Accelerate ordinary block YAML without changing the reference reader's results."""

import re
from typing import Any, override

try:
    from yaml import CBaseLoader, MappingNode, Node, ScalarNode, YAMLError
except ImportError:
    CBaseLoader = None

# One block entry per physical line, with bounded indentation. Flow collections,
# tags, aliases and multiline values need the reference parser.
_KEY = r"[A-Za-z0-9._-]+:(?= |$)"
_SCALAR = r"""(?:'(?:[^']|'')*'|"[^"\\]*"|(?!.*:(?: |$))[^ '"\[\]{}!&*#|>%@`?:-].*)"""
_TAIL = r"(?: ++(?:\#.*)?)?"
_LINE = re.compile(rf" {{0,64}}(?:(?:- ++)?{_KEY}(?: ++{_SCALAR})?{_TAIL}|- ++{_SCALAR}{_TAIL}| *+(?:\#.*)?)")
_UNUSUAL_BREAK = re.compile(r"[\x00-\x09\x0b-\x1f\x7f-\x9f\u2028\u2029\ufeff]")
_NULL = {"", "~", "null", "Null", "NULL"}


class _ReferenceParserError(Exception):
    """The input needs ruamel's YAML semantics or diagnostics."""


if CBaseLoader is not None:

    class _BlockLoader(CBaseLoader):
        """Read simple block mappings with no duplicate keys or plain null scalars."""

        @override
        def construct_mapping(self, node: MappingNode, deep: bool = False) -> dict[Any, Any]:
            mapping = super().construct_mapping(node, deep=deep)
            if len(mapping) != len(node.value):
                raise _ReferenceParserError
            return mapping

        @override
        def construct_scalar(self, node: Node) -> str:
            if isinstance(node, ScalarNode) and node.style in {None, ""} and node.value in _NULL:
                raise _ReferenceParserError
            return super().construct_scalar(node)


def read_block(text: str) -> dict[str, Any] | None:
    """Return a simple block mapping, or None when the reference parser is needed."""
    if CBaseLoader is None or _UNUSUAL_BREAK.search(text):
        return None
    if not all(_LINE.fullmatch(line) for line in text.split("\n")):
        return None
    try:
        loader = _BlockLoader(text)
        try:
            data = loader.get_single_data()
        finally:
            loader.dispose()
    except (_ReferenceParserError, YAMLError, RecursionError, UnicodeEncodeError):
        return None
    return data if isinstance(data, dict) else None
