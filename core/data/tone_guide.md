# Tone guide for Helix-family presets

General guidance for building and editing presets. It is advice, not a rule: the person's rig, ears and the song come first. Values are described in plain terms (low, mid, high share of a knob's range) because each effect's knobs have their own ranges: use describe_effect for the real ones.

## Level staging and safety
- Start with levels, mixes, gain and feedback modest (around the middle or lower) and raise in steps; ask the person how it sounds.
- Keep the preset's overall volume close to a neighbouring clean preset. A louder lead is made with a boost block or the amp's channel volume, not by pushing every output.
- Delay feedback above about 60-70% of its range can build up into a runaway wash; keep it lower unless the person asks for self-oscillation.
- Reverb and delay mix: ambient pads can use a high mix, but check it against the dry signal; most uses sit at 15-35%.
- Headphones and studio monitors show more fizz and low end than a guitar amp in a room. Read get_rig and choose cabs, mics and high cuts to suit.

## Block order that works (signal flow)
1. Wah / filter / compressor (a compressor before gain tightens the attack; after the amp it evens out clean playing).
2. Overdrive, fuzz or boost (a boost or overdrive into an amp adds drive and tightness; a fuzz usually wants to be first, before anything that buffers).
3. Amp and cab (or amp + IR). Without a cab or IR, an amp sounds harsh and fizzy on a full-range output.
4. Post-amp EQ if needed.
5. Modulation (chorus, phaser, flanger, tremolo), then delay, then reverb. Delay before reverb gives repeats that sit in the space; reverb before delay gives a spacey, blurred repeat.
- An HX Stomp holds 8 blocks in total and has a DSP limit: prefer fewer, better chosen blocks. Stereo versions of effects cost more DSP than mono.

## Fixing a problem
- Muddy: cut low end on the amp (Bass), raise a low cut on the cab or an EQ low cut (about 80-120 Hz), lower gain a little, and check pre-amp drive and a boost's bass. Lower reverb and delay mix; effects add wash.
- Harsh / fizzy: lower Treble and Presence, use a cab or IR with a high cut (about 5-7 kHz), lower the gain, try a darker mic or move it off-axis, and choose a warmer amp model.
- Thin: raise Bass and Mid a little, raise the cab's low cut lower, add a touch of drive, and check that a cab is present.
- Dull / dark: raise Treble and Presence, lower the cab's high cut, try a brighter mic, or add a mild treble boost before the amp.
- Boomy: lower Bass or Low Cut up; with a closer mic position the proximity adds bass, so move the mic back.
- Too much noise at high gain: a gate or noise suppression block; lower gain; single coils hum more than humbuckers.
- Notes smear in fast chords: lower gain, raise the low cut before the amp, shorten reverb decay and delay feedback, and tighten with a boost into the amp.

## Pick attack and dynamics
- A touch of compression before the amp with a slow attack (the first part of the note passes through) and moderate ratio keeps pick transients while evening sustain; a fast attack removes them.
- Amp "Sag", "Bias" and "Master" change how responsive the amp feels; lower sag and a higher master feel tighter, more sag and a lower master feel looser and more compressed.
- A boost (clean or mild overdrive) before the amp with the gain low and the tone slightly bright adds bite. Raising treble and presence a little brings out pick noise.
- Picking dynamics are lost with very high gain; for more attack, lower gain a bit and raise the output of a boost instead.
- Transient-shaping and a short, quiet "ping" delay (tens of milliseconds, low mix) can also emphasize the attack.

## Ambient and math-rock textures
- Ambient reverb: long decay, a high pre-delay of tens of milliseconds, a roll-off of both lows and highs in the reverb so it does not cloud the dry notes, and modulation for shimmer. Choose a reverb described as ambient, shimmer or hall; keep the mix modest on the first try.
- Math-rock clean tone: a bright, clean amp with headroom, a touch of compression, a short chorus or none, delay at a rhythmic subdivision (dotted eighth) with low feedback and a medium mix, and a plate or room reverb with a short to medium decay so complex rhythms stay clear.
- Tempo: set delay times from the song's tempo; the preset's tempo can be changed.
- Use snapshots for verse and chorus changes (a boost on in one, a reverb wash in another) rather than separate presets; footswitches for effects the player toggles mid-song.

## Style reference points (starting points, not exact recreations)
- Blues: a lightly overdriven amp, a mild overdrive in front, a low-mid compressor, spring or plate reverb.
- Classic rock: a cranked-style crunch amp, a touch of delay, mild reverb; lead boost on a snapshot.
- Hard rock / metal: a high-gain amp tightened with an overdrive boost, a gate, a tight cab; low reverb and delay.
- Clean funk / pop: a bright, high-headroom amp, compression, an auto-filter or chorus, almost no reverb.
- Ambient / post-rock: a clean amp, a swell or volume effect, a pitch or shimmer effect, long delay and reverb.
- Long solos in the style of famous players: choose the amp and drive the player is known for (use real_gear in search_effects), then add delay and reverb with moderate settings. Report what is sourced and what is a guess.

## Snapshots and footswitches
- Snapshots keep each effect's on/off and the knobs placed on snapshots; footswitches turn effects on and off. A knob that is not placed on snapshots has one value for all of them.
- Typical use: snapshot 1 clean, 2 rhythm, 3 lead (boost on, delay on), 4 ambient. Name them in up to 10 characters.
