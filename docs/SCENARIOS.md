# Scenarios

A **scenario** is the thing you pick on the title screen and share as a code: a kind of place, an era, the cars on the road, the radio, the light. People will want the place of their childhood. The procedural templates give the *kind* of place; the place compiler (M6) gives the *specific* one. Both use the same era layers, rosters and presets.

As built (`assets/scenarios/<id>.ron`, read by `crates/app/src/scenario.rs` with
`deny_unknown_fields`; the Worlds tab lists them in the fixed order of `scenario::BUILTIN`):
```
Scenario(
  id: "socal_beach_1984",              // the file stem; `?scenario=` / `--scenario`
  title: "Pacific Shore", year: 1984,  // what the Worlds tab says
  kind: "Beach town",                  // the kind of place, on the card
  region: "pacific_shore",             // assets/regions/<id>.ron: the zone rules
  layout: "pacific_shore",             // assets/layouts/<id>.ron: the drawn place
  grammar: "california_coast_80s.ron", // assets/grammar/<file>
  radio: "1984_socal",                 // assets/radio/<id>.ron: the dial starts on it
  palette: "socal_1985",               // a world::Palette
  default_time: (17, 40),              // the clock a world starts at, running
  default_vehicle: "gannet_gt",      // the car it starts in unless one was picked
  years: (1979, 1987),                 // the era: cars of these years are everyday cars
  heroes: [],                          // rare-by-age cars kept on the road (weight >= 0.05)
  stub: false,                         // optional: a world still being built ("coming")
)
```
Validation: years in order and the year within them, a known region, grammar, palette and preset, a
default car no newer than the years (nor built up later, `VehicleSpec::built`), heroes that are built-in
cars. Mirage Bowl (`mirage_bowl_2001`; the procedural Mirage Valley it replaced was `mirage_valley_2001`
and before that `inland_basin_2001`, and a saved
world choice, a saved radio pick or a `?scenario=` / `--scenario` naming an old id still finds it,
`scenario::RENAMED`) is `years: (1995, 2001)` and starts in the Halberd Coupe; its
`heroes` are the eleven 2001 hero cars (`docs/VEHICLES.md`), which no earlier world shows. The era filter and its weights are in
`docs/VEHICLES.md` (`year`). Each scenario has a 320×200 still, `assets/stills/<id>.still` (a 256-color palette and an index per texel,
64,768 bytes, committed; rendered with `tools/screenshot`, cropped clear of the HUD and quantized, see
`assets/stills/README.md`), laid out in an atlas four to a row for the Worlds tab.

**Switching worlds.** The menu's Worlds tab (`docs/CONTROLS_INPUT.md`) lists every scenario;
picking one saves it as the `scenario` setting and the platform reloads the game in it: the session's scene
moved to that world's procedural place, its start and default time (`SceneSetup::for_world`), the settings
kept, the radio off; the old app and renderer are dropped whole. A session starts in the world last picked
unless its scene names a place or a world (`?scenario=<id>` on the web, `--scenario <id>` natively; an id
that is not built in starts the first world and says so); with none saved it opens Mirage Bowl
(`scenario::DEFAULT`, `SceneSetup::with_saved_world`). The hand-laid test town is a fixture for tests and the
screenshot goldens, reached only by `place=town`. There is no title screen yet: the Worlds tab is
reached from the pause menu (and `?menu=worlds` opens the web build on it).

## Launch scenario
**`socal_beach_1984` — Pacific Shore, 1984.** A beach town drawn as a layout (`assets/layouts/pacific_shore.ron`): the beach and its pier, the strip with neon and palms a block in, a small downtown where the pier's avenue meets the center street, a park, and bungalow blocks on one grid to the foot of the coast range, with a lookout at each end. Golden hour, yacht rock and soft rock, pastels and stucco. The test of the whole idea.

## Next two (M7, after the slice works)
**`chicago_1977` — Lake City, 1977.** Region template `great_lakes_city`: a flat grid city on a lake. Lakefront drive with a beach and harbor, a dense Loop with mid-century towers, elevated rail (the L as a prop system: steel structure over streets, stations, the rumble), brick three-flats and bungalows in neighborhoods, wide boulevards, expressways with sodium lights, industrial river corridor with bridges. Winter-adjacent light (low sun, long shadows), brown brick and limestone palette. Radio: soul, disco, AOR, Chicago blues presets.

**`north_shore_suburb_1986` — Lincolnwood-style, 1986.** Region template `north_shore_suburb`: a flat, pre-war grid suburb at the city edge. Brick bungalows and 50s ranches on 40-foot lots with alleys and detached garages, parkway elms and maples, strip malls and a shopping center with a big parking field, a brutalist tower hotel as the landmark, a six-lane expressway along one edge with a rail line beside it, forest preserve and golf course green, a Jewish deli, a diner, a cemetery, a high school with a track. Flat and frank light, brick-red and beige palette, mercury-vapor streetlights going sodium. Radio: 80s pop, new wave, classic rock, oldies presets. The procedural version evokes it; the place compiler on the real bounding box is the childhood version.

## Third: the early 2000s (M8)
**`mirage_bowl_2001` — Mirage Bowl, 2001.** The authored `mirage_bowl` layout (below, "The Mirage
Bowl's map") dressed by the `socal_bowl` region template: the flat inland grid of a big
Southern California city at the turn of the century, inspired by the import street-racing culture
of the era and the films and shows that mythologized it (an influence, not a copy: no titles, no
names, no scenes reproduced). Wide industrial boulevards with four-lane straights, warehouse
districts with roll-up doors and chain-link, mini-malls with backlit box signs, stucco boxes,
palms on wide medians, a concrete flood-control channel you can drive down, a tiled downtown
tunnel, freeway overpasses and an on-ramp loop, a rail line with a grade crossing, an airfield
drag strip at the edge, a hills overlook at night with the city grid lit below, a desert highway
leaving town past truck stops. It is the world the game is judged in: a bare start (no scene keys, no
`--scene` flags, no world saved on the Worlds tab) opens it (`scenario::DEFAULT`). Daylight is its default
time, 15:30: hard afternoon sun on stucco and concrete, palm shadows across the boulevards (the
`sodium_night` palette's beiges, tans and terracotta read well in sun; its lamp and neon colors show only
when they light). Night is a clock away: sodium-orange street lamps, neon underglow on the tuner cars, a
lit race start line with a crowd that steps aside.

The deck (the player's own music, `docs/AUDIO_RADIO.md`) is named by the scenario's year:
**TAPE** for worlds up to 1989 (Pacific Shore 1984, the 1986 suburb), **CD** for
1990–2009 (Lake City 1994, Mirage Bowl 2001), **MP3** from 2010, by the scenario's `year` (`Kind::for_year`); switching
worlds renames it and keeps the library.

Era rules: the roster is filtered by year. A scenario has `years: (min, max)`; a car has a
`year`. Cars newer than the scenario's `max` never appear, in traffic, parked or on the vehicle
page. Older cars appear with weights that fall off with age (a 1984 coupe is rare but present in
2001; a 1969 muscle coupe is a hero car), so the 2000s world has its own cars plus a thinner slice
of the 80s roster, and the 80s world never sees a 2000s car.

Hero cars (`docs/backlog/MIRAGE2001.md`): a late-90s Japanese inline-six twin-turbo grand tourer; an
all-wheel-drive twin-turbo Japanese coupe with four round tail lamps; a late-60s big-block American
muscle coupe with a hood-mounted supercharger; a 90s front-drive Japanese tuner coupe with a tall
wing and a body kit; a rotary sports coupe; a Japanese all-wheel-drive rally sedan with a hood
scoop; a German compact sedan with a body kit; a mid-90s American V8 sports car. Traffic cars of
2001: a jellybean sedan, a mid-size SUV, a minivan, a full-size pickup, a compact hatch, a box
truck and semis on the freeway.
As built (M8 #4): the grand tourer is the Halberd Coupe and its Halberd Targa, the AWD coupe the
Tanager AWD, the muscle coupe the Destrier Coupe (a 1969 car `built` up in 2001, so the 1984 world never
shows it) and the tuner the Siskin Coupe (body kit, tall wing, aftermarket rims, underglow).
Part 2 (M8 #5): the rotary coupe is the Shrike Coupe, the rally sedan the Glaive Turbo (hood scoop, tall
wing, mud flaps), the compact sedan the Falchion Sedan (body kit) and the V8 sports car the Courser V8 (T-top).
The two late-90s roadsters, the Dunlin Roadster and the Palfrey Roadster (AWD), joined them after.
Lake City (`lake_city_1994`, years 1988–1994) is set in 1994. Its heroes are its North Side
summer-night cars: the Corvid Hatch (a 1994 pony car of its line's fourth generation: rounded,
T-tops, a strong small V8) and the Longbow Targa (the plastic-bodied V8 sports car late in its run,
roof panel out). Its traffic is its own early-90s cars, listed in the scenario's `locals` so no other
world shows them: the Kestrel Sedan (the aero family sedan, the car it starts in), the Whitcomb
Sedan (the full-size sedan; yellow ones are the city's cabs), the Roan Utility (the four-door sport
utility), the Oriole Sedan (the imported midsize) and the Mallet Bus (the forty-foot transit bus, on
downtown and strip main streets, traffic only), with the older 1980s cars by their age. Its shop
signs are its own (`lexicon_1994.ron`: hot dogs, beef, pizza, taverns, video, pagers); its radio
the `1994_chicago` preset.
The traffic cars (M8 #6) are the Plover Sedan, Sorrel Utility, Wren Minivan, Percheron Crew Cab, Linnet
Hatch, Sledge Box Truck and the Anvil Semi, which only traffic drives, on the freeway.

Set pieces (places, not missions; nothing can be hurt): the night street race (a four-wide start
line painted on an industrial boulevard, spectator cars and a crowd that clears, three opponent
cars that run the course as NPC racers when you line up), the truck run (a convoy of semis on the
desert highway at dawn you can run alongside), the train race (a grade crossing whose gates drop
as the train comes), the channel run (ramps into the flood channel and a long run under the
bridges), the tunnel, the drag strip (a lit quarter mile with a tree), the hills overlook, the
crew garage (a warehouse with the hero cars parked and a lit sign), a taco stand lot with lowriders.

"Change worlds": a World page listing every scenario as a card (title, year, a still, the cars and
stations it ships with); picking one reloads the place and persists; `?scenario=` on the web. Built (see
the format above), in the pause menu. Mirage Bowl's place is its own, the `mirage_bowl` layout under the
`socal_bowl` region template's zone rules
(`docs/WORLD_GENERATION.md`, "Inland basins"), dressed by its own grammar and the `sodium_night` palette
("The 2001 basin's grammar"), with its own `2001_basin` radio preset (`docs/AUDIO_RADIO.md`).

## Fourth: the Bay Loop (2005)
**`bay_loop_2005` — Bay Loop, 2005.** The first world built from an authored layout
(`assets/layouts/bay_loop.ron`, `docs/LAYOUTS.md`) instead of a scored template: a compressed bay
of the 2000s as one ring of districts around the water. A hilly city with a straight grid laid over
its crests at the north-west, a red bridge over the strait to the headlands and a lookout, the
headlands road round to an East Bay college town under its hills and an overlook road, a long bay
crossing back; south from the city the ridge and its ridge road, the foothill freeway, the strip on
the old highway, the university's open ground and the bayshore's office flats, to the flat South Bay
and the foothill village, with a causeway across the bay's south end. Zone rules are the
`bay_area` region template. Its look is the art direction's: the open space is a hard line
(`StreetPattern::Open`: no local streets, no lots, gold grass under oak stands), the city is painted
stucco row houses shoulder to shoulder over garage doors with bay windows and cornices (its own
grammar, `bay_area_2005.ron`), its grid climbing the crests at up to 22% (`street_grade`), and the
flats round the bay are long straight blocks of ranch and craftsman houses under oaks. Its palette is
`bay_2005` (painted pastels, slate water, gold hills); it borrows the basin's radio for now. Its four
`heroes` are the 2005 Bay heroes (`docs/VEHICLES.md`): the player starts in the Goshawk Turbo, the
Peninsula's turbo commuter, beside the Tulwar Sedan, the Petrel Roadster and the Lipizzan Sedan. The
2005 traffic cars fill its streets and lots; every car of 2000 to 2005 drives there at full weight,
older ones rarer.

## The Mirage Bowl's map
The 2001 world was first a procedural place, Mirage Valley, whose roads and districts came from
scored noise. The Mirage Bowl is its point of view drawn as an authored
layout (`assets/layouts/mirage_bowl.ron`, `docs/LAYOUTS.md`), and took its place: a city made to be seen from a car, in a bowl you can
always see the rim of. A flat floor of bungalows and one-story sheds; a mountain front across the
north with one high summit that the three-lane summit avenue drives straight at; lower ranges east
and west; rail yards to the south. Strip corridors line the boulevards and an old road cuts the
grid on a diagonal toward the summit. A few towers stand downtown on the summit avenue, against the
mountains; a lone knoll park in the flats and a spur of the front range carry lookouts over the
lights. The air is clear (`haze: 0.45`, the distance haze at under half its usual thickness) and the
hills close up with dark chaparral from 110 m, so the range stands over the whole floor. Its zone rules
(`socal_bowl`) keep the streets of the real region: straight grids wherever a
street goes, none on the open hillsides or in the parks, so no street loops off into the brush and
stops in a bulb. The valley freeway crosses the floor under
downtown on sound walls, every street passing over it and diamonds at the canyon, summit and palm
avenues; the wash, a concrete flood channel, comes down from the mountain front and runs out through
the yards under every street's bridge. A rail line comes in through the yards, crosses the avenues at grade
with gates and bridges the wash; an airfield lies at the south-east corner of the flats off the
tamarisk boulevard, its runway the drag strip. The set pieces are sited on this
map: the crew garage in the yards, the stands and roadside landmarks along the boulevards, the
city hall closing the view down the mirage boulevard, the letters on the mountain front where the
summit avenue points at them, a turnout at each lookout, and a tunnel on the freeway where no street crosses it.

## Later ideas (write them down when they come)
`miami_strip_1986` (deco, neon, causeways), `desert_highway_1971` (motels, gas stations, nothing for miles), `seattle_1992` (hills, rain, ferries), `nyc_outer_borough_1979`, `tokyo_ward_2005` (narrow streets, vending machines, elevated expressway), `la_valley_1999`, `austin_2012`.

## Rules
- Real place names are facts and may be used in titles for compiled places. Procedural templates use invented names.
- Era is approximate and honest; the goal is a feeling, not a museum.
- Each scenario ships with a radio preset file of real public stations whose terms allow listening (ad-free, listener-supported or college), plus folder hints for the user's own library; never audio.
- Influences are described generically: no film, show, game, studio or console titles, no real car names. Invented place names must also not be the names of fictional places from films, comics or games (a review caught one and it was renamed). A scenario may evoke an era's screen culture through its places, light and cars, never by reproducing a scene, a title, a line or a logo.
