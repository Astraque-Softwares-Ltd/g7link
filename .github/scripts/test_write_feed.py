# SPDX-License-Identifier: GPL-3.0-or-later
import importlib.util
import re
import unittest
from pathlib import Path

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("write_feed", HERE / "write-feed.py")
write_feed = importlib.util.module_from_spec(spec)
spec.loader.exec_module(write_feed)


class News(unittest.TestCase):
    def test_a_release_is_told_in_five_lines(self):
        """The same as desktop/app/src/updater/news.rs expects of the app's own lines."""
        changelog = (HERE / "../../CHANGELOG.md").read_text(encoding="utf-8")
        section = re.search(r"^## 0\.1\.44 .*?$(.*?)^## ", changelog, re.M | re.S).group(1)
        self.assertEqual(
            [(line["kind"], line["text"]) for line in write_feed.news(section)],
            [
                ("added", "Auto-zoom for screen recordings"),
                ("added", "Recordings made before this one can be zoomed by hand"),
                ("added", "Rings around clicks on more Wayland desktops"),
                ("changed", "Home starts with the phone"),
                ("fixed", "The recorder's window stays still"),
            ],
        )

    def test_the_first_of_each_kind_is_there_however_much_is_new(self):
        notes = "### Added\n\n- A.\n- B.\n- C.\n- D.\n- E.\n- F.\n\n### Fixed\n\n- G.\n- H.\n"
        self.assertEqual("".join(line["text"] for line in write_feed.news(notes)), "ABCDG")

    def test_a_point_is_its_bold_words_or_its_first_sentence_without_markdown(self):
        self.assertEqual(write_feed.headline("**Say `hi`,** then more."), "Say hi")
        self.assertEqual(write_feed.headline("See [the guide](https://example.com/a). And more."), "See the guide")
        long = write_feed.headline("word " * 40)
        self.assertTrue(long.endswith("word…") and len(long) <= write_feed.LONGEST_NEWS + 1)

    def test_notes_without_points_give_none(self):
        self.assertEqual(write_feed.news("**Full Changelog**: https://example.com"), [])
        self.assertEqual(write_feed.news(""), [])


if __name__ == "__main__":
    unittest.main()
