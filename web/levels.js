// On-foot story levels the native viewer already draws. Driving archives are
// not in this list. 07000005 is the port's test level (docs/systems/levels.md):
// The Exchange, part 1, the castle approach. Its archive is about 10.6 MB.

export const DEFAULT_LEVEL = '07000005';

export const LEVELS = [
  ['07000001', 'Double Cross 1'],
  ['07000002', 'Double Cross 2'],
  ['07000003', 'Double Cross 3'],
  ['07000004', 'Double Cross 4'],
  ['07000005', 'The Exchange 1 (castle approach)'],
  ['07000006', 'The Exchange 2'],
  ['07000007', 'The Exchange 3'],
  ['07000008', 'The Exchange 4'],
  ['07000009', 'Night Shift 1'],
  ['0700000a', 'Night Shift 2'],
  ['0700000b', 'Night Shift 3'],
  ['0700000c', 'Chain Reaction 1'],
  ['0700000d', 'Chain Reaction 2'],
  ['07000011', 'Phoenix Fire 1'],
  ['07000012', 'Phoenix Fire 2'],
  ['07000013', 'Phoenix Fire 4'],
  ['07000014', 'Countdown 1'],
  ['07000015', 'Countdown 2'],
  ['07000016', 'Countdown 3'],
  ['0700001b', 'Equinox'],
  ['0700004a', 'Phoenix Fire 3 (elevator)'],
];

// Same sentence as crates/nf-web/src/fly.rs WEBGPU_REQUIRED.
export const WEBGPU_REQUIRED = 'This level view needs WebGPU. The renderer stores its frame data in storage buffers, which WebGL2 does not provide. Use Chrome and leave ?backend=webgl off.';

export function levelFromSearch(search) {
  const id = new URLSearchParams(search).get('level');
  if (id && LEVELS.some(([code]) => code === id.toLowerCase())) return id.toLowerCase();
  return DEFAULT_LEVEL;
}

export function isStoryLevel(id) {
  return LEVELS.some(([code]) => code === id);
}
