"""Tests of the sounds' way into the game. Run them with `python3 -m unittest discover -s tools/sounds`."""

import io
import unittest
import wave

import take_in
from take_in import Refused

GOOGLE = "Google Terms of Service, effective 2026-07-30"


def clip(seconds=0.2, late=0.0, peak=0.5, rate=48_000, width=3, channels=1):
    """A WAV file of a steady level `peak`, silent for its first `late` seconds."""
    sample = int(peak * (2 ** (8 * width - 1) - 1)).to_bytes(width, "little", signed=True)
    silent = round(late * rate) * channels
    data = io.BytesIO()
    with wave.open(data, "wb") as out:
        out.setparams((channels, width, rate, 0, "NONE", ""))
        out.writeframes(bytes(silent * width) + sample * (round(seconds * rate) * channels - silent))
    return data.getvalue()


def origin(**changes):
    """An entry of the manifest."""
    entry = {"tool": "own script", "prompt": "", "made": "2026-12-29", "source": "own synthesis", "edits": ""}
    return {**entry, "licence": "own work, no third-party material", **changes}


class Page(unittest.TestCase):
    """What the shipped page asks for, and where clips go by it."""

    @classmethod
    def setUpClass(cls):
        cls.sounds = take_in.wanted_sounds(take_in.PAGE.read_text(encoding="utf-8"))

    def test_the_page_is_read_whole(self):
        folders = [sound[0].partition("/")[0] for sound in self.sounds.values()]
        counts = {folder: folders.count(folder) for folder in folders}
        self.assertEqual(counts, {"battle": 37, "abilities": 32, "interface": 22, "world": 12, "units": 132})
        self.assertEqual(self.sounds["claw_rake"], ("battle", 0.15, 0.35, False))
        self.assertEqual(self.sounds["match_victory"], ("interface", 3.0, 5.0, False))
        self.assertEqual(self.sounds["prism_beam"], ("battle", 1.6, 2.4, True))
        self.assertEqual(self.sounds["pulse_bot/order"], ("units/pulse_bot", 0.2, 0.6, False))

    def test_a_clip_goes_where_its_name_belongs(self):
        for path, target in {
            "trial/claw_rake_02.wav": "battle/claw_rake_02.ogg",
            "trial/ui_click_01.wav": "interface/ui_click_01.ogg",
            "trial/select_pulse_bot_01.wav": "units/pulse_bot/select_01.ogg",
            "units/pulse_bot/order_02.wav": "units/pulse_bot/order_02.ogg",
            "battle/prism_beam_loop_01.wav": "battle/prism_beam_loop_01.ogg",
            "world/building_burns_loop_01.wav": "world/building_burns_loop_01.ogg",
        }.items():
            self.assertEqual(take_in.place(path, self.sounds)[0], target)

    def test_a_wrong_name_is_refused(self):
        for path in (
            "trial/mix.wav",
            "trial/claw_rake.wav",
            "battle/laser_01.wav",
            "abilities/claw_rake_01.wav",
            "battle/claw_rake_loop_01.wav",
            "battle/prism_beam_01.wav",
            "units/nobody/select_01.wav",
            "units/pulse_bot/shout_01.wav",
        ):
            with self.subTest(path), self.assertRaises(Refused):
                take_in.place(path, self.sounds)


class Rules(unittest.TestCase):
    """The rules for a file and its origin."""

    def test_a_clip_that_keeps_the_rules_is_taken(self):
        take_in.check_sound(clip(), "claw_rake", ("battle", 0.15, 0.35, False))
        take_in.check_sound(clip(late=0.004), "claw_rake", ("battle", 0.15, 0.35, False))
        take_in.check_sound(clip(seconds=2, channels=2), "match_start", ("interface", 1.5, 2.5, False))

    def test_a_clip_that_breaks_a_rule_is_refused(self):
        for data in (
            clip(rate=44_100),
            clip(width=2),
            clip(channels=2),
            clip(peak=0.75),
            clip(peak=0.0),
            clip(late=0.006),
            clip(seconds=0.5),
            clip(seconds=0.1),
            clip()[:-300],
            b"RIFF",
        ):
            with self.subTest(len(data)), self.assertRaises(Refused):
                take_in.check_sound(data, "claw_rake", ("battle", 0.15, 0.35, False))
        with self.assertRaises(Refused):
            take_in.check_sound(clip(seconds=2), "match_start", ("interface", 1.5, 2.5, False))

    def test_only_a_clip_of_known_origin_and_free_licence_is_taken(self):
        flow = {"tool": "Google Flow, Omni 1.2 Flash", "licence": GOOGLE}
        for entry in (
            origin(),
            origin(licence="CC0 1.0 (https://creativecommons.org/publicdomain/zero/1.0/)"),
            origin(**flow, layers=[flow, {"licence": "CC0 1.0"}]),
        ):
            take_in.check_origin(entry)
        nameless = origin()
        del nameless["made"]
        for entry in (
            None,
            nameless,
            origin(source=""),
            origin(licence=""),
            origin(licence="CC BY 4.0"),
            origin(licence="as the files it is made of"),
            origin(licence=GOOGLE),
            origin(layers=[{"licence": "CC BY-NC 4.0"}]),
        ):
            with self.subTest(entry), self.assertRaises(Refused):
                take_in.check_origin(entry)


class Choice(unittest.TestCase):
    """Which clips a name means."""

    def test_a_folder_means_its_clips_but_not_the_mix(self):
        listed = ["battle/a_01.wav", "trial/a_01.wav", "trial/mix.wav"]
        self.assertEqual(take_in.find_clips(["trial/"], listed), ["trial/a_01.wav"])
        self.assertEqual(take_in.find_clips(["battle", "battle/a_01.wav"], listed), ["battle/a_01.wav"])
        with self.assertRaises(SystemExit):
            take_in.find_clips(["tria"], listed)


if __name__ == "__main__":
    unittest.main()
