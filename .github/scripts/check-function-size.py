#!/usr/bin/env python3
"""Function size hint (never fails): warn about long or branch-heavy functions touched by a pull request.

Scope: functions of counted source files (`.github/code-limits.toml` [source] and [[exclude]]) whose body overlaps
a line added or changed by `git diff -U0 BASE...HEAD`. Limits: `function_lines` and `function_branches` of [limits].

Languages analysed
  * Rust, Swift, Kotlin, C#: brace matching on a masked copy of the text in which comments and the contents of
    strings and chars are blanked out (Rust raw strings; Swift `#"..."#` and multi-line `\"\"\"`, with `\\(...)`
    interpolation; Kotlin `\"\"\"` raw strings and `${...}`; C# verbatim `@"..."`, interpolated `$"..."`, raw
    `\"\"\"`, preprocessor lines).
  * Python: `ast`.
Not analysed: shell, PowerShell, XAML, JavaScript/TypeScript, C/Go and the other counted extensions.
Kotlin functions with an expression body (`fun f() = ...`) and C# expression-bodied members (`=>`) have no braces
and are skipped; Swift computed properties and closures are not functions (a closure counts towards its function).

A function is flagged when it is longer than `function_lines` lines (signature to closing brace) or has more than
`function_branches` branches. Branches
  * Rust: `if` (so `else if`), match arms (`=>`), `for`, `while`, `loop`, `&&`, `||`; the `?` operator is NOT one.
  * Swift: `if`, `guard`, `for`, `while`, `case` labels, `catch`, `&&`, `||`.
  * Kotlin: `if`, `for`, `while`, `catch`, `when` arms (`->` directly inside a `when` block, lambda arrows do not
    count), `&&`, `||`.
  * C#: `if`, `for`, `foreach`, `while`, `case` labels, `catch`, switch-expression arms (`=>` directly inside a
    `x switch { ... }` block, lambda arrows do not count), `&&`, `||`.
  * Python: `if`/`elif`, `for`, `while`, `and`/`or`, `case`, conditional expressions.
A nested function or closure counts towards its enclosing function; named nested functions are also checked alone.

Test functions are skipped, as they are long tables by nature: Rust `#[test]`-style attributes; Python `test*`;
Swift `func test*` in a file that uses XCTest, or with an `@Test` attribute; Kotlin `@Test` and friends; C#
`[Fact]`, `[Theory]`, `[Test]`, `[TestMethod]`, `[TestCase]`. Helper functions in test code are checked.

Each flagged function gets a `::warning file=...,line=...` annotation and a row in `$GITHUB_STEP_SUMMARY`.
The exit code is always 0 (a file that cannot be analysed is reported and skipped).

Usage: check-function-size.py --base BASE [--head HEAD] | --self-test
"""
import ast
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import code_limits as cl  # noqa: E402

MAX_ANNOTATIONS = 40
SUFFIX_LANG = {".rs": "rust", ".swift": "swift", ".kt": "kotlin", ".kts": "kotlin", ".cs": "cs", ".py": "python"}
OPERAND_END = re.compile(r"[A-Za-z0-9_)\]?\"}]")
IDENT = re.compile(r"[A-Za-z0-9_]")
RUST_RAW = re.compile(r'b?r(#*)"')
CS_PREFIX = re.compile(r'(?:\$+@?|@\$*)"')


# ---------------------------------------------------------------- masking

def _noop(a, b):
    return None


def skip_balanced(text, i, lang):
    """text[i] is an opening bracket of an interpolation; return the index after its closing bracket."""
    pairs = {"{": "}", "(": ")"}
    stack = [pairs[text[i]]]
    n = len(text)
    j = i + 1
    while j < n and stack:
        c = text[j]
        if c in pairs:
            stack.append(pairs[c])
            j += 1
        elif c == stack[-1]:
            stack.pop()
            j += 1
        else:
            end = string_end(text, j, lang, _noop)
            j = end if end is not None and end > j else j + 1
    return j


def string_end(text, i, lang, blank):
    """If a string or char literal starts at text[i], blank its contents and return the index after it.

    Returns i + 1 for a Rust lifetime (not a literal) and None when nothing starts at i. `blank(a, b)` blanks a range.
    """
    n = len(text)
    c = text[i]
    if lang == "rust":
        if c in "rb" and (i == 0 or not IDENT.match(text[i - 1])):
            m = RUST_RAW.match(text, i)
            if m:
                end = text.find('"' + m.group(1), m.end())
                end = n if end < 0 else end + 1 + len(m.group(1))
                blank(m.start(), end)
                return end
        if c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            blank(i + 1, j)
            return j + 1
        if c == "'":
            return char_end(text, i, blank)
        return None
    if lang == "swift":
        if c in '#"':
            return swift_string(text, i, blank)
        return None
    if lang == "kotlin":
        if c == '"':
            return kotlin_string(text, i, blank)
        if c == "'":
            return char_end(text, i, blank)
        return None
    if lang == "cs":
        if c in '$@"':
            m = CS_PREFIX.match(text, i)
            if m and (i == 0 or not IDENT.match(text[i - 1])):
                return cs_string(text, m.end() - 1, blank, verbatim="@" in m.group(0), interpolated="$" in m.group(0))
            if c == '"':
                return cs_string(text, i, blank, verbatim=False, interpolated=False)
            return None
        if c == "'":
            return char_end(text, i, blank)
    return None


def char_end(text, i, blank):
    """Char literal at text[i] == "'": `'x'`, `'\\n'`, `'\\u0041'`; a Rust lifetime is not blanked."""
    if text[i + 1:i + 2] == "\\":
        j = text.find("'", i + 2)
        j = i + 1 if j < 0 else j
        blank(i + 1, j)
        return j + 1
    if text[i + 2:i + 3] == "'" and text[i + 1:i + 2] != "\n":
        blank(i + 1, i + 2)
        return i + 3
    return i + 1


def kotlin_string(text, i, blank):
    n = len(text)
    if text.startswith('"""', i):
        j = i + 3
        while j < n:
            if text.startswith("${", j):
                j = skip_balanced(text, j + 1, "kotlin")
            elif text.startswith('"""', j):
                while text.startswith('"', j + 3):  # `""""` ends the string with the last three quotes
                    j += 1
                blank(i + 3, j)
                return j + 3
            else:
                j += 1
        blank(i + 3, n)
        return n
    j = i + 1
    while j < n and text[j] != '"':
        if text[j] == "\\":
            j += 2
        elif text.startswith("${", j):
            j = skip_balanced(text, j + 1, "kotlin")
        elif text[j] == "\n":
            break
        else:
            j += 1
    blank(i + 1, j)
    return j + 1


def swift_string(text, i, blank):
    """`"..."`, `\"\"\"...\"\"\"` and the same with `#` delimiters; None when `#` does not start a string."""
    n = len(text)
    j = i
    while j < n and text[j] == "#":
        j += 1
    if text[j:j + 1] != '"':
        return None
    hashes = j - i
    multi = text.startswith('"""', j)
    quote = '"""' if multi else '"'
    close = quote + "#" * hashes
    esc = "\\" + "#" * hashes
    k = j + len(quote)
    while k < n:
        if text.startswith(esc + "(", k):
            k = skip_balanced(text, k + len(esc), "swift")
        elif text.startswith(esc, k):
            k += len(esc) + 1
        elif text.startswith(close, k):
            blank(j + len(quote), k)
            return k + len(close)
        elif not multi and text[k] == "\n":
            break
        else:
            k += 1
    blank(j + len(quote), min(k, n))
    return min(k, n)


def cs_string(text, i, blank, verbatim, interpolated):
    """text[i] is the opening quote (the `$`/`@` prefix is before it)."""
    n = len(text)
    quotes = 0
    while text[i + quotes:i + quotes + 1] == '"':
        quotes += 1
    if quotes >= 3:  # raw string literal: closed by the same number of quotes
        end = text.find('"' * quotes, i + quotes)
        end = n if end < 0 else end
        blank(i + quotes, end)
        return min(end + quotes, n)
    if quotes == 2:  # the empty string
        return i + 2
    j = i + 1
    while j < n:
        c = text[j]
        if verbatim and c == '"':
            if text[j + 1:j + 2] == '"':
                j += 2
                continue
            break
        if not verbatim and c == '"':
            break
        if not verbatim and c == "\\":
            j += 2
        elif interpolated and c == "{" and text[j + 1:j + 2] == "{":
            j += 2
        elif interpolated and c == "{":
            j = skip_balanced(text, j, "cs")
        elif not verbatim and c == "\n":
            break
        else:
            j += 1
    blank(i + 1, min(j, n))
    return j + 1


def mask(text, lang):
    """Return text of the same length with comments and the contents of strings and chars replaced by spaces.

    Newlines are kept. String delimiters (`"`) are kept so that a string still reads as an operand.
    """
    out = list(text)
    n = len(text)
    i = 0

    def blank(a, b):
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = text[i]
        two = text[i:i + 2]
        if two == "//":
            j = text.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif two == "/*":
            nested = lang != "cs"
            depth, j = 1, i + 2
            while j < n and depth:
                if nested and text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif lang == "cs" and c == "#" and not text[text.rfind("\n", 0, i) + 1:i].strip():
            j = text.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)  # `#region It's here`, `#if`, `#pragma`
            i = j
        else:
            end = string_end(text, i, lang, blank)
            i = end if end is not None and end > i else i + 1
    return "".join(out)


# ---------------------------------------------------------------- shared helpers

def newline_offsets(text):
    return [m.start() for m in re.finditer("\n", text)]


def line_of(offsets, pos):
    """1-based line number of character offset pos (offsets: sorted newline offsets)."""
    lo, hi = 0, len(offsets)
    while lo < hi:
        mid = (lo + hi) // 2
        if offsets[mid] < pos:
            lo = mid + 1
        else:
            hi = mid
    return lo + 1


def line_start(offsets, line):
    """Character offset of the first character of 1-based line `line`."""
    return offsets[line - 2] + 1 if line > 1 else 0


def match_brace(masked, open_pos):
    depth = 0
    for k in range(open_pos, len(masked)):
        ch = masked[k]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return k
    return None


def next_token_start(masked, pos):
    """Index of the next non-space character at or after pos (len(masked) when none)."""
    while pos < len(masked) and masked[pos].isspace():
        pos += 1
    return pos


def find_body(masked, pos, lang, stop_at_equals=False):
    """Index of the `{` that opens the body of a declaration whose signature continues at pos, else None.

    Brackets are balanced; a `;` at depth 0 (Rust, C#), an `=` at depth 0 (`stop_at_equals`: expression body), a `}` at
    depth 0 or, for Swift and Kotlin, a line break whose next token cannot continue the signature end the search.
    """
    depth = 0
    k = pos
    n = len(masked)
    while k < n:
        ch = masked[k]
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth -= 1
            if depth < 0:
                return None
        elif depth == 0:
            if ch == "{":
                return k
            if ch == ";" and lang in ("rust", "cs"):
                return None
            if ch == "}":
                return None
            if ch == "=" and stop_at_equals and masked[k + 1:k + 2] not in ("=", ">") and masked[k - 1:k] not in "=!<>":
                return None
            if ch == "\n" and lang in ("swift", "kotlin"):
                nxt = next_token_start(masked, k)
                if not (masked[nxt:nxt + 1] == "{" or re.match(r"where\b|->|throws\b|rethrows\b|async\b|,|&|:", masked[nxt:nxt + 9])):
                    return None
        k += 1
    return None


def preceding_attribute_text(lines, start, prefix_marks):
    """Text of the attribute lines directly above line `start` (1-based) plus the part of that line before the keyword."""
    parts = []
    k = start - 2
    while k >= 0 and lines[k].strip().startswith(prefix_marks):
        parts.append(lines[k])
        k -= 1
    return "\n".join(parts)


# ---------------------------------------------------------------- branch counting

def count_ops(body, lang):
    """Count branches in masked body text (Rust, Swift, Kotlin, C#)."""
    count = len(re.findall(r"\bif\b", body)) + len(re.findall(r"\bwhile\b", body))
    if lang == "rust":
        count += len(re.findall(r"\bfor\b(?!\s*<)", body)) + len(re.findall(r"\bloop\b", body)) + body.count("=>")
    elif lang == "swift":
        count += len(re.findall(r"\b(?:for|guard|case|catch)\b", body))
    elif lang == "kotlin":
        count += len(re.findall(r"\b(?:for|catch)\b", body)) + arm_arrows(body, "kotlin")
    elif lang == "cs":
        count += len(re.findall(r"\b(?:for|foreach|case|catch)\b", body)) + arm_arrows(body, "cs")
    for op in ("&&", "||"):
        for m in re.finditer(re.escape(op), body):
            prev = body[:m.start()].rstrip()[-1:]
            # Rust: `||` after an operator or an opening bracket is a closure without arguments, `&&` a double reference.
            if lang != "rust" or (prev and OPERAND_END.match(prev)):
                count += 1
    return count


def arm_arrows(body, lang):
    """Arms of Kotlin `when` and C# switch expressions: arrows whose innermost `{` block is such a block."""
    arrow = "->" if lang == "kotlin" else "=>"
    blocks = []  # per open `{`: [is_arm_block, bracket depth inside it]
    count = 0
    i = 0
    n = len(body)
    while i < n:
        ch = body[i]
        if ch == "{":
            blocks.append([opens_arm_block(body, i, lang), 0])
        elif ch == "}":
            if blocks:
                blocks.pop()
        elif ch in "([":
            if blocks:
                blocks[-1][1] += 1
        elif ch in ")]":
            if blocks:
                blocks[-1][1] -= 1
        elif body.startswith(arrow, i):
            if blocks and blocks[-1][0] and blocks[-1][1] == 0:
                count += 1
            i += len(arrow) - 1
        i += 1
    return count


def opens_arm_block(body, brace, lang):
    before = body[:brace].rstrip()
    if lang == "cs":
        return re.search(r"\bswitch$", before) is not None
    if re.search(r"\bwhen$", before):
        return True
    if before.endswith(")"):
        depth = 0
        for k in range(len(before) - 1, -1, -1):
            if before[k] == ")":
                depth += 1
            elif before[k] == "(":
                depth -= 1
                if depth == 0:
                    return re.search(r"\bwhen\s*$", before[:k]) is not None
    return False


# ---------------------------------------------------------------- per-language function finders

def find_rust(text, masked, offsets, lines):
    for m in re.finditer(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", masked):
        body_open = find_body(masked, m.end(), "rust")
        close = match_brace(masked, body_open) if body_open is not None else None
        if close is None:
            continue
        start = line_of(offsets, m.start())
        yield (m.group(1), start, line_of(offsets, close), count_ops(masked[body_open:close + 1], "rust"),
               rust_is_test(lines, start))


def rust_is_test(lines, start):
    k = start - 2
    while k >= 0:
        stripped = lines[k].strip()
        if stripped.startswith(("#[", "//")):
            if re.search(r"#\[(?:[\w:]*::)?(?:test|test_case|rstest|quickcheck)\b", stripped):
                return True
            k -= 1
            continue
        break
    return False


def find_swift(text, masked, offsets, lines):
    uses_xctest = "XCTest" in text
    pattern = re.compile(r"\bfunc\s+([^\s(<]+)|\b(init|deinit)\b(?=\s*[?!]?\s*[(<{])|\bsubscript\b(?=\s*[(<])")
    for m in pattern.finditer(masked):
        name = m.group(1) or m.group(2) or "subscript"
        body_open = find_body(masked, m.end(), "swift")
        close = match_brace(masked, body_open) if body_open is not None else None
        if close is None:
            continue
        start = line_of(offsets, m.start())
        attrs = preceding_attribute_text(lines, start, "@") + "\n" + lines[start - 1][:m.start() - line_start(offsets, start)]
        is_test = bool(re.search(r"@Test\b", attrs)) or (uses_xctest and re.match(r"test(?:[A-Z0-9_]|$)", name) is not None)
        yield name, start, line_of(offsets, close), count_ops(masked[body_open:close + 1], "swift"), is_test


KOTLIN_TEST = re.compile(r"@(?:[\w.]*\.)?(?:Test|ParameterizedTest|RepeatedTest|TestFactory)\b")


def find_kotlin(text, masked, offsets, lines):
    for m in re.finditer(r"\bfun\b\s*(?:<[^>(]*>\s*)?(?:[\w.<>?, ]+\.)?(`[^`\n]+`|[A-Za-z_][A-Za-z0-9_]*)\s*(?=[(<])", masked):
        name = m.group(1)
        if name == "interface":
            continue
        body_open = find_body(masked, m.end(), "kotlin", stop_at_equals=True)
        close = match_brace(masked, body_open) if body_open is not None else None
        if close is None:
            continue
        start = line_of(offsets, m.start())
        attrs = preceding_attribute_text(lines, start, "@") + "\n" + lines[start - 1][:m.start() - line_start(offsets, start)]
        yield name, start, line_of(offsets, close), count_ops(masked[body_open:close + 1], "kotlin"), bool(KOTLIN_TEST.search(attrs))


CS_NOT_METHODS = {
    "if", "for", "foreach", "while", "switch", "catch", "using", "lock", "fixed", "return", "new", "nameof", "typeof",
    "sizeof", "await", "when", "base", "this", "default", "checked", "unchecked", "throw", "yield", "else", "do",
    "in", "is", "as", "out", "ref", "var", "stackalloc", "delegate", "where", "from", "select", "and", "or", "not",
}
CS_TYPE_KEYWORDS = {"class", "struct", "record", "interface", "enum", "new", "namespace", "typeof", "return", "throw"}
CS_TEST_ATTR = re.compile(r"[\[,]\s*(?:\w+\.)*(?:Fact|Theory|Test|TestMethod|TestCase|DataTestMethod)\b(?!\w)")


def find_cs(text, masked, offsets, lines):
    for m in re.finditer(r"([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^<>(){};]*>)?\s*\(", masked):
        name = m.group(1)
        if name in CS_NOT_METHODS:
            continue
        paren = m.end() - 1
        depth, k = 0, paren
        while k < len(masked):
            if masked[k] == "(":
                depth += 1
            elif masked[k] == ")":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        if depth != 0:
            continue
        tail = re.match(r"(?:\s*where\b[^{};=]*|\s*:\s*(?:base|this)\s*\((?:[^()]|\([^()]*\))*\))?\s*\{", masked[k + 1:k + 400])
        if not tail:
            continue
        body_open = k + tail.end()
        # The declaration starts after the previous `;`, `{` or `}`; it needs a type or modifier before the name
        # (or be a constructor, which has modifiers), and must not be a type declaration or `new T(...) {`.
        boundary = max(masked.rfind(";", 0, m.start()), masked.rfind("{", 0, m.start()), masked.rfind("}", 0, m.start()))
        head = masked[boundary + 1:m.start()]
        words = re.findall(r"[A-Za-z_][A-Za-z0-9_]*", re.sub(r"\[[^\]]*\]", " ", head))
        if not words and not head.strip():
            continue
        if any(w in CS_TYPE_KEYWORDS for w in words[-2:]) or head.rstrip().endswith((".", "=", "(", ",", "?", ":", "=>", "!")) and not words:
            continue
        if re.search(r"[=(,]\s*$", head):
            continue
        close = match_brace(masked, body_open)
        if close is None:
            continue
        attrs = "".join(re.findall(r"\[[^\]]*\]", head))
        first = next_token_start(masked, boundary + 1)
        while masked[first:first + 1] == "[":  # leading attributes are not part of the signature
            end = masked.find("]", first)
            first = next_token_start(masked, end + 1) if end >= 0 else m.start()
        start = line_of(offsets, min(first, m.start()))
        yield name, start, line_of(offsets, close), count_ops(masked[body_open:close + 1], "cs"), bool(CS_TEST_ATTR.search(attrs))


def python_functions(text):
    tree = ast.parse(text)
    for node in ast.walk(tree):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            branches = 0
            for sub in ast.walk(node):
                if isinstance(sub, (ast.If, ast.For, ast.AsyncFor, ast.While, ast.IfExp, ast.match_case)):
                    branches += 1
                elif isinstance(sub, ast.BoolOp):
                    branches += len(sub.values) - 1
            start = min([node.lineno] + [d.lineno for d in node.decorator_list])
            yield node.name, start, node.end_lineno, branches, node.name.startswith("test")


FINDERS = {"rust": find_rust, "swift": find_swift, "kotlin": find_kotlin, "cs": find_cs}


def find_functions(text, lang):
    """List of (name, start_line, end_line, branches, is_test) for every function with a body."""
    if lang == "python":
        return list(python_functions(text))
    masked = mask(text, lang)
    return list(FINDERS[lang](text, masked, newline_offsets(text), text.splitlines() or [""]))


def language_of(path):
    for suffix, lang in SUFFIX_LANG.items():
        if path.lower().endswith(suffix):
            return lang
    return None


# ---------------------------------------------------------------- diff and report

def added_lines(diff):
    """Return {path: set of changed line numbers on the HEAD side} from a `-U0` diff."""
    result, path = {}, None
    for line in diff.splitlines():
        if line.startswith("+++ "):
            path = line[6:] if line.startswith("+++ b/") else None
            if path:
                result.setdefault(path, set())
        elif line.startswith("@@") and path:
            m = re.match(r"@@ -\S+ \+(\d+)(?:,(\d+))? @@", line)
            if m:
                first, count = int(m.group(1)), int(m.group(2) if m.group(2) is not None else 1)
                result[path].update(range(first, first + count) if count else (first, first + 1))
    return result


def flagged(functions, touched, max_lines, max_branches):
    """Functions touched by the change that are over a limit: list of (name, start, length, branches)."""
    rows = []
    for name, start, end, branches, is_test in functions:
        if is_test or not any(start <= ln <= end for ln in touched):
            continue
        length = end - start + 1
        if length > max_lines or branches > max_branches:
            rows.append((name, start, length, branches))
    return rows


def run(base, head):
    config = cl.load_config()
    max_lines = config["limits"]["function_lines"]
    max_branches = config["limits"]["function_branches"]
    diff = subprocess.run(
        ["git", "diff", "--no-color", "-M", "-U0", f"{base}...{head}"],
        check=True, capture_output=True, text=True, errors="replace",
    ).stdout
    findings = []
    for path, touched in sorted(added_lines(diff).items()):
        lang = language_of(path)
        if not touched or lang is None or not cl.is_source(path, config) or cl.exclusion(path, config):
            continue
        shown = subprocess.run(["git", "show", f"{head}:{path}"], capture_output=True)
        if shown.returncode != 0:
            continue
        if cl.has_generated_header(shown.stdout):
            continue
        try:
            functions = find_functions(shown.stdout.decode("utf-8", errors="replace"), lang)
        except (SyntaxError, ValueError, RecursionError) as error:
            print(f"function size: skipped {path}: {error}")
            continue
        for name, start, length, branches in flagged(functions, touched, max_lines, max_branches):
            findings.append((path, name, start, length, branches))
    report(findings, max_lines, max_branches)
    return 0


def report(findings, max_lines, max_branches):
    print(f"function size: {len(findings)} touched function(s) over {max_lines} lines or {max_branches} branches")
    for path, name, start, length, branches in findings[:MAX_ANNOTATIONS]:
        print(
            f"::warning file={path},line={start}::函数 `{name}` 有 {length} 行、{branches} 个分支"
            f"（提示上限 {max_lines} 行、{max_branches} 个分支）；请考虑拆分（提示，不阻塞）"
        )
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary and findings:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(f"### 函数长度（提示）\n\n本 PR 改动触及的函数超过 {max_lines} 行或 {max_branches} 个分支（不阻塞，请考虑拆分）：\n\n")
            handle.write("| 文件 | 函数 | 行 | 行数 | 分支 |\n| --- | --- | --- | --- | --- |\n")
            for path, name, start, length, branches in findings:
                handle.write(f"| `{path}` | `{name}` | {start} | {length} | {branches} |\n")


# ---------------------------------------------------------------- self-test

RUST_SAMPLE = '''
use std::fmt;
const RAW: &str = r#"fn fake() { if x { } } // not code"#;
trait T { fn decl(&self); fn with_default(&self) { if true { } } }
/// docs with { brace
fn small<'a>(x: &'a str) -> char {
    let c = '{'; let d = '\\''; /* } */ let _ = "}";
    if x.is_empty() { return c; } // }
    d
}
fn branchy(a: bool, b: bool, v: Option<u8>) -> Result<(), ()> {
    let f = || 1;
    let g = |x: u8| x;
    let r = &&a;
    if a && b || !a { }
    else if b { }
    match v { Some(1) => {}, Some(_) => {}, None => {} }
    for _ in 0..1 {} while a {} loop { break; }
    let z = v.ok_or(())?;
    let _ = (f, g, r, z);
    Ok(())
}
#[test]
fn long_test() {
%s
}
fn long_one() {
%s
}
'''

PY_SAMPLE = '''
def f(a, b):
    if a and b or a:
        for x in a:
            pass
    return 1 if b else 2

def test_x():
    if True:
        pass
'''

SWIFT_SAMPLE = '''import XCTest
protocol P { func decl(_ x: Int) -> Int
  func other() }
let raw = #"func fake() { if x { } }"#
let multi = """
func alsoFake() { if x { } }
  \\(call("}")) and "quotes" { }
"""
final class Tests: XCTestCase {
    func testLong() { if true { } }
    func helper() { if true { } }
}
struct S {
    // func commented() { if x { } }
    func small<T>(_ x: T, f: () -> Void = {}) -> String where T: Equatable {
        let s = "}\\(x)" + "{"
        return s
    }
    @discardableResult
    func branchy(_ a: Bool, _ b: Bool) throws -> Int {
        guard a else { return 0 }
        if a && b || !a { }
        else if b { }
        switch 3 { case 1: break; case 2: break; default: break }
        for _ in 0..<2 { }
        while a { }
        do { try f() } catch { }
        return 1
    }
    init(x: Int) { if x > 0 { } }
    @Test func swiftTesting() { if true { } }
}
'''

KOTLIN_SAMPLE = '''package p
interface I { fun decl(): Int
  fun other() }
val raw = """fun fake() { if (x) { } }
  ${"}"} and "quotes" """
class C {
    // fun commented() { if (x) { } }
    fun small(x: Int): String { val s = "}${x}" + "{"; return s }
    fun expr(x: Int) = x + 1
    @Test fun aTest() { if (true) { } }
    fun <T> T.ext(a: Boolean): Int {
        if (a) { }
        else if (!a && a || a) { }
        for (i in 0..1) { }
        while (a) { }
        val r = when (a) { true -> 1; false -> 2 }
        val g = list.map { x -> x + 1 }
        try { } catch (e: Exception) { }
        return 1
    }
    fun `spaced name`() { if (true) { } }
}
'''

CS_SAMPLE = '''using System;
#region It's a region
namespace N {
public class C {
    private string raw = @"{ if (x) { } } "" still string";
    private string interp = $"{(a ? "}" : "{")} and {{ braces }}";
    private string multi = """
        if (x) { } " quote
        """;
    public int Expr(int x) => x + 1;
    public void Small(int x) { var s = "}"; var c = '{'; /* } */ }
    [Fact]
    public void ATest() { if (true) { } }
    [Theory, InlineData(1)]
    public void AnotherTest(int x) { if (true) { } }
    public C(int x) : base() { if (x > 0) { } }
    public async Task<int> Branchy(bool a, bool b) where T : class
    {
        if (a && b || !a) { }
        else if (b) { }
        switch (1) { case 1: break; case 2: break; default: break; }
        foreach (var i in list) { }
        for (;;) { }
        while (a) { }
        try { } catch (Exception) { }
        var r = a switch { true => 1, false => 2 };
        var f = list.Select(x => x + 1);
        var o = new Foo(1) { A = 1 };
        using (var s = new S()) { }
        return 1;
    }
}
}
'''


def self_test():
    body = "    let x = 1;\n" * 85
    funcs = {n: (s, e, b, t) for n, s, e, b, t in find_functions(RUST_SAMPLE % (body, body), "rust")}
    assert "fake" not in funcs and "decl" not in funcs, funcs
    assert funcs["with_default"][2] == 1, funcs["with_default"]
    assert funcs["small"][2] == 1, funcs["small"]  # the char '{', the block comment and the string do not count
    assert funcs["branchy"][2] == 10, funcs["branchy"]  # 2 ifs (one is else-if), &&, ||; 3 arms; for, while, loop; `?` and closures are not branches
    assert funcs["long_test"][3] and not funcs["long_one"][3], funcs
    start, end, _, _ = funcs["long_one"]
    assert end - start + 1 == 88, (start, end)
    rows = flagged(find_functions(RUST_SAMPLE % (body, body), "rust"), set(range(1, 400)), 80, 20)
    assert [r[0] for r in rows] == ["long_one"], rows  # the test function is skipped
    assert flagged(find_functions(RUST_SAMPLE % (body, body), "rust"), {2}, 80, 20) == []  # untouched
    assert [r[0] for r in flagged(find_functions(RUST_SAMPLE % (body, body), "rust"), set(range(1, 400)), 80, 3)] == ["branchy", "long_one"]

    py = {n: (s, e, b, t) for n, s, e, b, t in python_functions(PY_SAMPLE)}
    assert py["f"][2] == 1 + 2 + 1 + 1 and py["test_x"][3], py

    sw = {n: (s, e, b, t) for n, s, e, b, t in find_functions(SWIFT_SAMPLE, "swift")}
    assert set(sw) == {"testLong", "helper", "small", "branchy", "init", "swiftTesting"}, sw  # decls and strings are not functions
    assert sw["testLong"][3] and not sw["helper"][3] and sw["swiftTesting"][3], sw
    assert sw["small"][2] == 0, sw["small"]  # the string contents and the default closure `{}` do not count
    assert sw["branchy"][2] == 10, sw["branchy"]  # guard, if, &&, ||, else-if, 2 cases, for, while, catch

    kt = {n: (s, e, b, t) for n, s, e, b, t in find_functions(KOTLIN_SAMPLE, "kotlin")}
    assert set(kt) == {"small", "aTest", "ext", "`spaced name`"}, kt  # no decl, no expression body, no string content
    assert kt["aTest"][3] and not kt["small"][3], kt
    assert kt["small"][2] == 0, kt["small"]
    assert kt["ext"][2] == 1 + 1 + 2 + 1 + 1 + 2 + 1, kt["ext"]  # if, else-if, &&, ||, for, while, 2 when arms (the lambda arrow is not one), catch

    cs = {n: (s, e, b, t) for n, s, e, b, t in find_functions(CS_SAMPLE, "cs")}
    assert set(cs) == {"Small", "ATest", "AnotherTest", "C", "Branchy"}, cs  # no expression body, no `new Foo(1) {`, no `using (...) {`
    assert cs["ATest"][3] and cs["AnotherTest"][3] and not cs["Small"][3], cs
    assert cs["Small"][2] == 0, cs["Small"]
    assert cs["Branchy"][2] == 1 + 2 + 1 + 2 + 1 + 1 + 1 + 1 + 2, cs["Branchy"]  # if, &&, ||, else-if, 2 cases, foreach, for, while, catch, 2 arms

    diff = "\n".join([
        "diff --git a/a.rs b/a.rs", "--- a/a.rs", "+++ b/a.rs", "@@ -1,2 +10,3 @@", "@@ -9 +20 @@", "@@ -30,2 +40,0 @@",
        "diff --git a/gone.rs b/gone.rs", "--- a/gone.rs", "+++ /dev/null", "@@ -1 +0,0 @@",
    ])
    assert added_lines(diff) == {"a.rs": {10, 11, 12, 20, 40, 41}}, added_lines(diff)
    assert language_of("x/Foo.swift") == "swift" and language_of("a.kts") == "kotlin" and language_of("a.sh") is None
    print("check-function-size self-test ok")
    return 0


def main(argv):
    args = argv[1:]
    if args == ["--self-test"]:
        return self_test()
    base, head = None, "HEAD"
    while args:
        flag = args.pop(0)
        if flag == "--base" and args:
            base = args.pop(0)
        elif flag == "--head" and args:
            head = args.pop(0)
        else:
            print(__doc__)
            return 2
    if base is None:
        print(__doc__)
        return 2
    return run(base, head)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
