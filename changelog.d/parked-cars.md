### Fixed
- A braked `d3::Vehicle` holds on a slope its tyres can hold. It slid slowly
  downhill (0.13 m/s on 20 degrees), because the tyres gripped only while they
  slipped.
- A parked car that fell asleep wakes when a wheel's motor torque, brake torque
  or steering changes, and when the ground under a wheel moves, is removed or
  is no longer there. It stayed in place, even in the air.
