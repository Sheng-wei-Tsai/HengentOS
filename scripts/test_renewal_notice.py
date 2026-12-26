import datetime as dt
import json
from pathlib import Path
import tempfile
import unittest
from renewal_notice import dispatch


class Delivery(unittest.TestCase):
    def test_quiet_hours_dedup_and_failure_retry(self):
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory) / "sent.json"
            row = {"key": "a", "body": "private"}
            sent = []
            now = dt.datetime(2026, 12, 26, 9)
            for hour in [0, 8, 21, 23]:
                dispatch([row], now.replace(hour=hour), state, sent.append)
            self.assertFalse(state.exists())

            def fail(_):
                raise OSError()

            with self.assertRaises(SystemExit):
                dispatch([row], now, state, fail)
            self.assertFalse(state.exists())
            dispatch([row, row], now, state, sent.append)
            dispatch([row], now.replace(hour=20), state, sent.append)
            self.assertEqual(sent, [row])
            self.assertEqual(json.loads(state.read_text()), {"a": "2026-12-26"})
            dispatch([{"key": "new"}], now, state, sent.append)
            self.assertEqual(len(sent), 2)
