# Everyday use

How to do the usual things with the app. A key that cannot be used right now is grey, and a touch on it says why. [The table at the end](#why-is-this-key-locked) has all of the reasons.

The names in the pictures belong to the example that [`spool try`](getting-started.md) shows, so you can follow every step there without a printer.

## Print something

1. In OrcaSlicer, slice for the X2D and press **Upload**. Or share a file whose name ends in `.gcode.3mf` with the app from another app on the phone.
2. Open **Files** and tap the file. For each filament the app has picked the spool that fits best. A tap on the spool shows the others.
3. Look at the picture of the bed, and tick **The bed is clear**.
4. Press **Start print**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/start-dark.webp">
  <img alt="The page of a file on the unfolded phone: its picture, the spools, and on the right the live picture of the bed above the tick and the key Start print" src="assets/start-light.webp">
</picture>

The page then says what the printer is doing until the first layer is down, and about when it will be done. Three switches stand above the key: **Level bed** and **Timelapse** are on, **Flow test** is off.

A file with several plates appears once for each plate, because a print is always one plate. A file that you send again moves to the top and is kept only once.

Nothing ever starts by itself, not even if OrcaSlicer is set to print right after the upload. The tick is asked for before every print, because nobody but you can see whether the last part is still there.

## Watch it

**Print** has the picture, the time that is left, the layer, the four temperatures, and the spool in use. Pinch the full picture to look closer.

- **Pause** acts at once. **Stop** asks first, because a print that was stopped cannot go on.
- The key says "Pausing" until the printer has confirmed it. If nothing happens, the page says "Pause didn't work" and shows what is true now.
- Put the phone away. [Alerts](phone.md#alerts) come when the print is done or needs you.

A running print needs neither the app nor the server. It comes from the printer's USB stick.

## When it has paused itself

The page **Needs a look** opens with the live picture and one sentence about what the printer has seen. You decide: **It looks fine, resume** or **Stop the print**. The printer's own message with its number stands below.

If a filament has run out, the page names the slot, the material and the colour, and the three steps. **Resume** lights up as soon as the printer has the new filament.

## Skip a part that has come loose

With several parts on the plate, open **Skip a part** on the page Print. Tap the part in the picture or its number, look at it once more, and press **Skip part 4**. The others go on. A part that was skipped cannot be brought back in this print.

The line is only there if the file says which move belongs to which part. In OrcaSlicer the setting "Label objects" does that.

## Change the filament

1. Open **Filament** and tap a slot.
2. Press **Unload** or **Load**. Four lines follow what the printer does, for about two minutes. You can leave the page meanwhile.

**A spool with a chip** fills in everything by itself. **A spool without one** is asked about once: material, colour, and how many grams are on it. From then on the app counts what each print has used.

**A spool outside** on the left or right is loaded by hand. The app says when to push the filament in, and asks whether it came out of the nozzle.

If a spool gets stuck, the page says so and offers **Try again**. After five minutes without that, the heat goes off.

## Dry filament

Open **Filament**, then **Dry the filament**. The highest temperature is the one that the most sensitive spool in the AMS bears, and the page says which spool that is. Two things have to be done first, and the page checks the first one itself: no filament is left in the nozzles, and the ends are pulled out of the AMS and fastened to their spools.

| Material | Drying | Loading at | Nozzle |
| --- | --- | --- | --- |
| PLA | 45°, 12 h | 220° | 190 to 230° |
| PETG | 65°, 12 h | 250° | 220 to 270° |
| ABS | 65°, 12 h | 270° | 240 to 280° |
| ASA | 65°, 12 h | 260° | 240 to 280° |
| TPU | 65°, 12 h | 225° | 200 to 250° |
| PC | 65°, 12 h | 275° | 260 to 290° |
| PA | 65°, 12 h | 260° | 240 to 280° |

These come from the maker's profiles, and a spool with a chip brings its own. For ABS, ASA, PC and PA the AMS 2 Pro is not hot enough to do much, and the page says so.

## Heat, air and movement

**Control** has all three. On the unfolded phone they are on one page.

- **Heat.** Pull the pointer along the scale, or press plus and minus. The printer hears of it when you let go. **Warm up left nozzle and bed** does both for PLA, PETG or ABS. What is heated while nothing prints goes off after 30 minutes, and a line says when. The time can be changed in the settings.
- **Air.** **Cooling** for PLA, **Keep warm** for ABS and the like, and the four fans. A print sets its own.
- **Move.** Home, the arrows, 1 or 10 mm. **Push out** and **Pull back** move filament by 10 mm and need a nozzle of at least 180°.

## After the print

The page shows how long the print took, what it used, and how warm the bed still is. **Tell me when the bed is cool** sends an alert below 30°. In a warm chamber above 27°, the bed also counts as cool when it is at most 3° warmer than the chamber. After a lost connection the alert waits for a new temperature reading.

**Watch the timelapse** opens the video, and **Save to phone** keeps it. **Print again** opens the page of the file and starts nothing.

## See what the printer tried to reach

**Log** begins with the most important number of all: how many packets got out. With the guard it has to be **0**. Below it stands what was stopped today, and then everything that has happened, with who did it: you, the printer, the app or the guard. Scroll on for the days before.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/log-dark.webp">
  <img alt="The page Log on the unfolded phone: a large 0 with the words Nothing got out, and next to it what was stopped today" src="assets/log-light.webp">
</picture>

Without the guard the page says "No guard here" and counts nothing.

## Why is this key locked

The service checks the same list once more when a press arrives, so an old page cannot get around it. Of several reasons you see the first.

| Key | The page says | Until |
| --- | --- | --- |
| Start print | globe-trophy is still printing | It is done |
| | Filament is drying | It is done, or you stop it on the Filament page |
| | Slot 1 is being loaded | About two minutes |
| | This file needs another nozzle | The nozzle in the printer has the size that the file was sliced for |
| | No spool fits the left nozzle | A spool of that material is there |
| | No USB stick in the printer. Or: can't be used, can only be read | There is a good one. It holds the files |
| | The door is open | It is closed |
| | The bed is not marked as clear | You have looked and ticked the box |
| Load, Unload, Read again, Save | Locked while it prints | The print is over. It needs its filament where it is |
| Home and all moves | Locked while it prints | The print is over. Moving parts by hand would ruin the layer |
| Push out, Pull back | The left nozzle is cold | It has 180° |
| Start drying | Filament is still in a nozzle | You have unloaded it. Drying would bake it in |
| | The filament ends are still in the AMS | You have pulled them out and ticked the box |
| Resume | Slot 3 is empty | The AMS has pulled in the new filament |
| Skip a part | This is the last part | Never. Stop the print instead |
| All of them | The printer isn't answering | It is back |
| | This page was old | At once. Another print runs by now, so look again |
