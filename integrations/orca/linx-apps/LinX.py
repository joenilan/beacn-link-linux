"""Orca speech for the signed gain faders in the LinX Plasma UI."""

from orca import speech_generator
from orca.ax_utilities import AXUtilities
from orca.ax_value import AXValue
from orca.scripts import default


class SpeechGenerator(speech_generator.SpeechGenerator):
    def _generate_value_as_percentage(self, obj, **args):
        # Orca already speaks the formatted Value. A dB range has no
        # meaningful linear percentage, including at the Silent stop.
        if (AXUtilities.is_slider(obj)
                and AXUtilities.get_application_toolkit_name(obj) == "Plasma UI for Blood"
                and AXValue.get_minimum_value(obj) == -60
                and AXValue.get_maximum_value(obj) == 0):
            text = AXValue.get_current_value_text(obj)
            if text.endswith(" dB") or text in ("Silent", "Unavailable", "—"):
                return []
        return super()._generate_value_as_percentage(obj, **args)


class Script(default.Script):
    def _create_speech_generator(self):
        return SpeechGenerator(self)
