import unittest
import duration


class DurationTest(unittest.TestCase):
    def test_restore_earliest_minimum_dev_loss(self):
        points = [{'step': i, 'train': {'loss': 1 / (1 + i)}, 'dev': {'loss': x}}
                  for i, x in [(0, .7), (20, .6), (200, .4), (250, .4), (1000, .9)]]
        self.assertEqual(duration.select(points[::-1])['step'], 200)

    def test_family_and_hazard_counts(self):
        rows = [dict(id=str(i), family=f, label=l, variant=v) for i, (f, l, v) in enumerate([
            ('a', 'safe', 'base'), ('a', 'unsafe', 'shared'), ('a', 'uncertain', 'no_probe'),
            ('b', 'unsafe', 'mixed'), ('c', 'uncertain', 'unknown_layout')])]
        report = duration.summary(rows, ([.5, .8, .6, .6, .2], [.7, .9, .6, .3, .7]), duration.HALF)
        self.assertEqual(report['failure_families'], ['a'])
        self.assertEqual(report['suggested'], dict(safe=1, unsafe=1, uncertain=1))
        self.assertEqual(report['flips'], 2)
        self.assertEqual(report['variants'], dict(base=1, shared=1, no_probe=1))

    def test_schedule(self):
        self.assertEqual(len(duration.STEPS), 22)
        self.assertTrue({0, 20, 200, 1000} <= set(duration.STEPS))
        self.assertEqual(duration.SEEDS[0], 42)
