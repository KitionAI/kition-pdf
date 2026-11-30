import test from 'node:test'
import assert from 'node:assert/strict'
import { fromView, rectFromView, rectToView, toView, turnedSize, turnsOf } from './viewRotation.ts'

test('turns wrap round', () => {
  assert.deepEqual([turnsOf(0), turnsOf(1), turnsOf(4), turnsOf(-1), turnsOf(5)], [0, 1, 0, 3, 1])
})

test('a quarter turn clockwise puts the page top-left at the view top-right', () => {
  // A 200 x 100 page turned once shows 100 x 200; its top-left corner goes to the top-right.
  assert.deepEqual(turnedSize(200, 100, 1), [100, 200])
  assert.deepEqual(toView([0, 0], 200, 100, 1), [100, 0])
  assert.deepEqual(toView([200, 0], 200, 100, 1), [100, 200])
  assert.deepEqual(toView([10, 20], 200, 100, 2), [190, 80])
  assert.deepEqual(toView([0, 0], 200, 100, 3), [0, 200])
})

test('from the view back to the page undoes each turn', () => {
  for (const turns of [0, 1, 2, 3]) {
    for (const point of [[0, 0], [13, 77], [200, 100], [150.5, 3.25]]) {
      assert.deepEqual(fromView(toView(point, 200, 100, turns), 200, 100, turns), point, `turns ${turns}`)
    }
    const rect = [10, 20, 60, 45]
    assert.deepEqual(rectFromView(rectToView(rect, 200, 100, turns), 200, 100, turns), rect, `rect, turns ${turns}`)
    const shown = rectToView(rect, 200, 100, turns)
    assert.ok(shown[0] < shown[2] && shown[1] < shown[3])
  }
})
