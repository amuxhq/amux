"""Failure probes for the iOS copy review boundary; run by strings-lint.sh."""

import json
from pathlib import Path
import tempfile
import unittest

import strings_lint as lint


class SwiftLiterals(unittest.TestCase):
    def test_comments_do_not_hide_following_copy(self):
        source = '/* "ignored" /* nested */ */ // "ignored too"\nText("Read Me")'
        items = lint.literals(source)
        self.assertEqual([item.key for item in items], ["Read Me"])
        self.assertTrue(items[0].in_ui)

    def test_interpolation_and_fallback_words_are_both_marked_as_ui(self):
        source = r'Text("Hello \(name ?? "friend"), \(count) hosts")'
        items = lint.literals(source)
        self.assertCountEqual([item.key for item in items], ["friend", "Hello %@, %@ hosts"])
        self.assertTrue(all(item.in_ui for item in items))

    def test_non_ui_literals_are_not_marked_as_ui(self):
        source = 'let key = "operation"\nImage(systemName: "gear")\nlet msg = "debug log"'
        items = lint.literals(source)
        self.assertEqual(len(items), 3)
        self.assertTrue(all(not item.in_ui for item in items))

    def test_raw_multiline_and_unicode_are_not_escape_hatches(self):
        source = '''Text(#"""
    Pair with \\#(name ?? "host")?
    Second line
    """#)
    Text("Hosts \\u{00B7} 3")
    '''
        items = lint.literals(source)
        self.assertCountEqual([item.key for item in items],
                              ["host", "Pair with %@?\nSecond line", "Hosts · 3"])
        self.assertTrue(all(item.in_ui for item in items))

    def test_escaped_quotes_and_nested_calls_do_not_end_interpolation(self):
        source = r'Text("A \(name.replacingOccurrences(of: "\"", with: "quote")) Z")'
        self.assertCountEqual([item.key for item in lint.literals(source)],
                              ['"', 'quote', 'A %@ Z'])

    def test_unterminated_input_is_refused(self):
        for source in ['Text("unfinished)', '/* unfinished', r'Text("\(name)']:
            with self.subTest(source=source), self.assertRaises(ValueError):
                lint.literals(source)


class InventoryBoundary(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.write_catalogue(lint.CATALOGUE, ["Pair", "Hello %@", "friend"])
        self.write_catalogue(lint.DEBUG_CATALOGUE, ["Report"])
        self.write(lint.EXEMPTIONS, json.dumps({"version": 2, "files": {}}))
        self.source = Path("apps/apple/Packages/AmuxFeatures/Sources/Feature.swift")
        self.write(self.source, r'Text("Pair"); Text("Hello \(name ?? "friend")")')

    def write(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def write_catalogue(self, path, keys):
        self.write(path, json.dumps({"sourceLanguage": "en", "version": "1.0", "strings": {
            key: {"comment": "Test copy", "localizations": {"en": {
                "stringUnit": {"state": "translated", "value": key}}}} for key in keys}}))

    def test_reviewed_copy_and_non_ui_strings_pass(self):
        self.write(
            self.source,
            'let wireKey = "operation"\nImage(systemName: "gear")\nText("Pair")\nText("+\\(n)")\nText("⋯")\n',
        )
        self.assertEqual(lint.check(self.root)[0], [])

    def test_uncatalogued_ui_calls_fail(self):
        cases = [
            'Text("Missing view copy")',
            'Button("Missing button") {}',
            'Label("Missing label", systemImage: "star")',
            '.navigationTitle("Missing title")',
            '.accessibilityLabel("Missing voiceover")',
            '.accessibilityLabel(pinned ? "Pair" : "Missing ternary branch")',
            'String(localized: "Missing localized copy")',
            'AmuxLabel("Missing uikit label")',
            'AmuxButton(identifier: "ok.btn", label: "Missing button label")',
            'AmuxMenuItem(title: "Missing menu item") {}',
            'UIAlertController(title: "Pair", message: "Missing alert body", preferredStyle: .alert)',
            r'Text("Hello \(name ?? "missing fallback")")',
        ]
        for snippet in cases:
            with self.subTest(snippet=snippet):
                self.write(self.source, snippet)
                complaints, _ = lint.check(self.root)
                self.assertTrue(any("uncatalogued UI copy literal" in issue for issue in complaints))

    def test_debug_and_test_support_are_excluded_from_ui_literal_lint(self):
        self.write(Path("apps/apple/Amux/Debug/DebugDoor.swift"), 'Text("Unreviewed debug button")')
        self.write(
            Path("apps/apple/Packages/AmuxTestSupport/Sources/Harness.swift"),
            'Text("Unreviewed harness label")',
        )
        self.assertEqual(lint.check(self.root)[0], [])

    def test_exemption_survives_line_reformatting_and_catches_staleness(self):
        self.write(lint.EXEMPTIONS, json.dumps({"version": 2, "files": {
            str(self.source): [{"literal": '"~/example"', "count": 1, "reason": "Example path"}]}}))
        self.write(self.source, 'TextField("~/example", text: $dir)')
        self.assertEqual(lint.check(self.root)[0], [])
        # Reformatting the surrounding line does not break the exemption.
        self.write(self.source, '    TextField(\n        "~/example",\n        text: $dir\n    )')
        self.assertEqual(lint.check(self.root)[0], [])
        # Removing the use catches the stale exemption.
        self.write(self.source, 'Text("Pair")')
        self.assertTrue(any("stale" in issue for issue in lint.check(self.root)[0]))

    def test_missing_reason_or_english_value_is_refused(self):
        self.write(lint.EXEMPTIONS, json.dumps({"version": 2, "files": {
            str(self.source): [{"literal": '"~/example"', "count": 1}]}}))
        with self.assertRaisesRegex(ValueError, "no reason"):
            lint.check(self.root)
        self.write(lint.EXEMPTIONS, json.dumps({"version": 2, "files": {}}))
        self.write(lint.CATALOGUE, json.dumps({"sourceLanguage": "en", "version": "1.0",
                                              "strings": {"Pair": {"comment": "A button"}}}))
        with self.assertRaisesRegex(ValueError, "English value"):
            lint.check(self.root)

    def test_forbidden_copy_punctuation_is_refused(self):
        for key in ["Offline — retry", "Wait...", "Done!", "Failed; retry", "Host's state"]:
            with self.subTest(key=key):
                self.write_catalogue(lint.CATALOGUE, [key])
                with self.assertRaisesRegex(ValueError, "punctuation"):
                    lint.check(self.root)

    def test_duplicate_catalogue_keys_are_refused(self):
        self.write(lint.CATALOGUE, '{"strings": {}, "strings": {}}')
        with self.assertRaisesRegex(ValueError, "duplicate key"):
            lint.check(self.root)


if __name__ == "__main__":
    unittest.main()
