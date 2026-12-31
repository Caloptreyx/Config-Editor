import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { allowedChildKinds, inferFlatScalar, scalarFromText } from '../frontend/src/lib/formats.ts';
import { isValidScalar, type Node, type TextNode } from '../frontend/src/lib/node.ts';

describe('allowedChildKinds', () => {
  test('json and yaml allow everything but datetime at any depth', () => {
    for (const format of ['json', 'yaml'] as const) {
      const kinds = allowedChildKinds(format, [0, 3, 1]);
      assert.ok(kinds.includes('null') && kinds.includes('array') && kinds.includes('object'));
      assert.ok(!kinds.includes('datetime'));
    }
  });

  test('toml allows datetime but never null', () => {
    const kinds = allowedChildKinds('toml', [0]);
    assert.ok(kinds.includes('datetime'));
    assert.ok(!kinds.includes('null'));
  });

  test('properties and env are flat scalar maps', () => {
    for (const format of ['properties', 'env'] as const) {
      assert.deepEqual(allowedChildKinds(format, []), ['string', 'integer', 'float', 'boolean']);
      assert.deepEqual(allowedChildKinds(format, [0]), []);
    }
  });

  test('ini allows sections at the root and only scalars inside them', () => {
    assert.ok(allowedChildKinds('ini', []).includes('object'));
    assert.deepEqual(allowedChildKinds('ini', [2]), ['string', 'integer', 'float', 'boolean']);
    assert.deepEqual(allowedChildKinds('ini', [2, 0]), []);
  });
});

describe('scalarFromText', () => {
  const plain = (value: string): TextNode => ({ kind: 'string', value, plain: true });

  test('unquoted yaml values take the type of what is typed', () => {
    const cases: [string, Node][] = [
      ['10', { kind: 'integer', value: '10' }],
      ['007', { kind: 'integer', value: '007' }],
      ['0x1F', { kind: 'integer', value: '0x1F' }],
      ['12345678901234567890', { kind: 'integer', value: '12345678901234567890' }],
      ['1.10', { kind: 'float', value: '1.10' }],
      ['-.5e3', { kind: 'float', value: '-.5e3' }],
      ['.inf', { kind: 'float', value: '.inf' }],
      ['default', plain('default')],
      ['1.21.4', plain('1.21.4')],
      ['1_000', plain('1_000')],
      ['.', plain('.')],
      // read by the backend, so the field stays a text field while typing
      ['true', plain('true')],
      ['null', plain('null')],
      ['yes', plain('yes')],
    ];
    const origins: TextNode[] = [plain('x'), { kind: 'integer', value: '8' }, { kind: 'float', value: '0.5' }];
    for (const origin of origins) {
      for (const [text, expected] of cases) {
        const node = scalarFromText('yaml', origin, text);
        assert.deepEqual(node, expected, `${origin.kind} -> ${text}`);
        assert.ok(isValidScalar(node, 'yaml'), text);
      }
    }
  });

  test('an emptied yaml number is invalid, emptied yaml text is not', () => {
    const emptied = scalarFromText('yaml', { kind: 'integer', value: '8' }, '');
    assert.ok(!isValidScalar(emptied, 'yaml'));
    assert.deepEqual(scalarFromText('yaml', emptied as TextNode, 'default'), plain('default'));
    assert.deepEqual(scalarFromText('yaml', plain('x'), ''), plain(''));
  });

  test('quoted text, and any json or toml value, keeps its kind', () => {
    for (const text of ['10', 'true', 'null', '']) {
      for (const format of ['yaml', 'json', 'toml'] as const) {
        assert.deepEqual(scalarFromText(format, { kind: 'string', value: 'x' }, text), { kind: 'string', value: text });
      }
    }
    for (const format of ['json', 'toml'] as const) {
      const node = scalarFromText(format, { kind: 'integer', value: '1' }, '007');
      assert.deepEqual(node, { kind: 'integer', value: '007' });
      assert.ok(!isValidScalar(node, format));
    }
  });
});

describe('inferFlatScalar', () => {
  test('follows the backend inference exactly', () => {
    const cases: [string, Node][] = [
      ['true', { kind: 'boolean', value: true }],
      ['false', { kind: 'boolean', value: false }],
      ['True', { kind: 'string', value: 'True' }],
      ['25565', { kind: 'integer', value: '25565' }],
      ['-1', { kind: 'integer', value: '-1' }],
      ['007', { kind: 'string', value: '007' }],
      ['0.5', { kind: 'float', value: '0.5' }],
      ['1.', { kind: 'string', value: '1.' }],
      ['1e3', { kind: 'string', value: '1e3' }],
      ['', { kind: 'string', value: '' }],
      [' 1', { kind: 'string', value: ' 1' }],
    ];
    for (const [text, expected] of cases) {
      assert.deepEqual(inferFlatScalar(text), expected, JSON.stringify(text));
    }
  });
});
