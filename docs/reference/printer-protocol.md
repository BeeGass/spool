# The printer's language

How the X2D talks to a program in the same network, in LAN Only and Developer Mode: its ports, its reports, its commands, and how it takes files. This is what SPOOL builds on, and what [`spool pretend`](configuration.md#spool-pretend) imitates.

> [!WARNING]
> The maker has not published any of this. It was read in [public sources](#sources) and put together, and nobody has compared it with a real X2D yet. [Tell if yours behaves in another way](https://github.com/BeeGass/spool/issues/new?template=printer.yml).

## Connections

| Port on the printer | Protocol | Used for | SPOOL has it open |
| --- | --- | --- | --- |
| 8883 | MQTT 3.1.1 in TLS | Reports and commands | Always |
| 990, data on 50000 to 50100 | FTPS, encrypted from the first byte | Copying files, fetching and deleting timelapses | For one transfer, then closed |
| 322 | RTSP in TLS, `/streaming/live/1` | The camera | While somebody watches, and for single pictures |

The user name is `bblp` everywhere, and the password is the access code, eight letters or digits that the printer shows under LAN Only.

**MQTT.** A client subscribes to `device/<serial>/report` and sends to `device/<serial>/request`. The printer wants a sign of life, and SPOOL sends one every 30 seconds. A complete report has some 20 KB.

**The certificate** is not signed by anybody that a computer knows. Its common name is the serial number. SPOOL stores the SHA-256 hash of the certificate when the printer is connected for the first time and compares the serial number with the one that was typed. From then on it talks only to a printer that shows this certificate and proves that it holds the key. For the camera, go2rtc and ffmpeg cannot do that check, and are told not to try.

**Silence.** SPOOL asks for the version after 10 seconds without a message, because that is a small answer. After 30 seconds without any, the printer counts as not answering, and SPOOL connects anew every 10 seconds.

## Reports

A report often holds only what has changed. A complete one has `"msg": 0`, a change `"msg": 1`. Objects are merged key by key. A list replaces the old list, except the lists whose entries have an `id` (`ams`, `tray`, `device.extruder.info`, `device.airduct.parts`), which are merged by it.

All of these fields are inside `print`:

| What | Field |
| --- | --- |
| Printing, paused, finished | `gcode_state`: `IDLE`, `PREPARE`, `SLICING`, `RUNNING`, `PAUSE`, `FINISH`, `FAILED` |
| What it is doing while it gets ready | `stg_cur`, a number, see [below](#getting-ready) |
| Minutes left, percent | `mc_remaining_time`, `mc_percent` |
| Layer, and how many there are | `layer_num`, `total_layer_num` |
| Name of the print | `subtask_name` |
| Speed | `spd_lvl`, 1 to 4: silent, standard, sport, ludicrous |
| Nozzles, bed, chamber | `device.extruder.info[]` (id 1 left, id 0 right), `device.bed.info.temp`, `device.ctc.info.temp`, as [packed numbers](#packed-numbers) |
| Which spool feeds a nozzle | `device.extruder.info[].snow` |
| Which one is on its way | `device.extruder.info[].star`, else `ams.tray_tar` |
| Nozzle size | `device.nozzle.info[]` (id 1 left, id 0 right), `diameter` |
| Light | `lights_report[]`, entries `chamber_light` and `chamber_light2` |
| Air path, fans in percent | `device.airduct.modeCur` (0 cooling, 1 keep warm), `device.airduct.parts[]` (id 16 part, 32 left side, 160 right side, 48 exhaust) |
| Slots 1 to 4 | `ams.ams[0].tray[]`: `tray_type`, `tray_sub_brands`, `tray_color` (RRGGBBAA), `tray_weight`, `remain` in percent, `nozzle_temp_min`, `nozzle_temp_max`, `drying_temp`, `drying_time`. `ams.tray_exist_bits` says which slots are filled. `ams.ams_exist_bits` is 0 when no AMS is connected |
| Spools outside | `vir_slot[]`, id 254 left, 255 right |
| Humidity and warmth in the AMS | `ams.ams[0].humidity_raw`, `ams.ams[0].temp` |
| Drying | `ams.ams[0].dry_time` in minutes left, `dry_setting` |
| Loading | `ams_status`: high byte 1 while a filament changes, low byte the step |
| Parts that were skipped | `s_obj` |
| Door, top cover | `stat`, bits 23 and 24 |
| USB stick | `aux`, bits 12 and 13: 0 none, 1 good, 2 faulty, 3 read only |
| "Store sent files on external storage" | `cfg`, bit 19 |
| Developer Mode | `fun`, bit 29: clear means on |
| Liveview | `ipcam.rtsp_url`, which is `disable` when off |
| Messages | `print_error`, `hms[]`, see [below](#messages) |

`stat`, `aux`, `cfg` and `fun` are hexadecimal numbers written as text. `remain` is -1 for a spool without a chip.

### Packed numbers

A temperature holds the target and the present value in one number:

$$
v = 65536 \cdot T_{\text{target}} + T_{\text{now}}
$$

- $T_{\text{target}} = \lfloor v / 65536 \rfloor$: what it was set to, 0 for off.
- $T_{\text{now}} = v \bmod 65536$: what it is now.

`snow` names the source of a nozzle in a similar way, as $256 \cdot \text{unit} + \text{tray}$. The units 254 and 255 are the spools outside.

### An example

```json
{"print":{"gcode_state":"RUNNING","stg_cur":0,"mc_percent":87,"mc_remaining_time":27,"layer_num":431,"total_layer_num":500,"subtask_name":"globe-trophy","spd_lvl":2,
 "device":{"extruder":{"info":[{"id":0,"temp":38},{"id":1,"temp":14418140,"snow":1}]},"bed":{"info":{"temp":3932220}},"ctc":{"info":{"temp":31}}}}}
```

- Left nozzle: $14418140 = 65536 \cdot 220 + 220$, so it is at 220° and set to 220°.
- Right nozzle: $38 = 65536 \cdot 0 + 38$, so it is at 38° and off.
- Bed: $3932220 = 65536 \cdot 60 + 60$, so it is at 60° and set to 60°. The chamber has 31° and is not heated.
- `snow` 1 is unit 0, tray 1, which is slot 2.

### Getting ready

| What it does | `stg_cur` |
| --- | --- |
| Heating | 2, 4, 7, 8, 11, 13, 14, 19, 22, 24, 29, 49, 54, 58, 63, 73 to 77 |
| Levelling the bed | 1, 3, 39, 40, 47, 48 |
| First layer | 10, 51, or 0 or 255 before layer 2 |

While the printer heats up it already does everything that does not need the last degree: it looks at the bed, brings the filament in and cleans the nozzle.

### Messages

`print_error` is a number. Written in hexadecimal with 8 digits it is the code of the manual: 50348044 is `0300400C`, shown as `0300 400C`. `hms[]` holds further messages as `attr` and `code`, shown as four groups. The upper half of `code` is the severity: 1 fatal, 2 serious, 3 common, 4 only information.

The texts, about 1,700 for `print_error` and 6,400 for `hms`, come from the project [ha-bambulab](https://github.com/greghesp/ha-bambulab). A code can have different texts for different models: SPOOL takes the one for the X2D, else the one for the H2D, which has the same two nozzles, else the general one.

A stop by hand arrives as `FAILED` with the message `0300 400C`. That is no fault.

## Commands

`sequence_id` counts up with every command, as text, and comes back in the reply. The numbers in this list are examples. Nozzle 1 is the left one and 0 the right one.

```text
complete report  {"pushing":{"sequence_id":"1","command":"pushall","version":1,"push_target":1}}
version          {"info":{"sequence_id":"2","command":"get_version"}}
pause            {"print":{"sequence_id":"3","command":"pause","param":""}}
resume           {"print":{"sequence_id":"4","command":"resume","param":""}}
  after message  {"print":{"sequence_id":"5","command":"resume","err":"03008003","param":"reserve","job_id":"<job_id>"}}
stop             {"print":{"sequence_id":"6","command":"stop","param":""}}
skip parts       {"print":{"sequence_id":"7","command":"skip_objects","obj_list":[187]}}
light            {"system":{"sequence_id":"8","command":"ledctrl","led_node":"chamber_light","led_mode":"on","led_on_time":500,"led_off_time":500,"loop_times":0,"interval_time":0}}
speed            {"print":{"sequence_id":"9","command":"print_speed","param":"2"}}
nozzle           {"print":{"sequence_id":"10","command":"set_nozzle_temp","extruder_index":1,"target_temp":220}}
bed              {"print":{"sequence_id":"11","command":"set_bed_temp","temp":60}}
chamber          {"print":{"sequence_id":"12","command":"set_ctt","ctt_val":45}}
air path         {"print":{"sequence_id":"13","command":"set_airduct","modeId":0,"submode":-1}}
fan              {"print":{"sequence_id":"14","command":"set_fan","fan_index":2,"speed":70}}
home             {"print":{"sequence_id":"15","command":"back_to_center"}}
move             {"print":{"sequence_id":"16","command":"xyz_ctrl","axis":"X","dir":1,"mode":1}}
push filament    {"print":{"sequence_id":"17","command":"set_extrusion_length","extruder_index":1,"length":10}}
load slot 1      {"print":{"sequence_id":"18","command":"ams_change_filament","ams_id":0,"slot_id":0,"target":0,"curr_temp":220,"tar_temp":220}}
load outside     {"print":{"sequence_id":"19","command":"ams_change_filament","ams_id":255,"slot_id":0,"target":255,"curr_temp":220,"tar_temp":220}}
unload           {"print":{"sequence_id":"20","command":"ams_change_filament","ams_id":0,"slot_id":255,"target":255,"curr_temp":220,"tar_temp":220}}
it came out      {"print":{"sequence_id":"21","command":"ams_control","param":"done"}}
try again        {"print":{"sequence_id":"22","command":"ams_control","param":"resume"}}
read the chip    {"print":{"sequence_id":"23","command":"ams_get_rfid","ams_id":0,"slot_id":0,"mode":0}}
spool details    {"print":{"sequence_id":"24","command":"ams_filament_setting","ams_id":0,"slot_id":2,"tray_id":2,"tray_info_idx":"GFG99","setting_id":"","tray_color":"3468B2FF","nozzle_temp_min":220,"nozzle_temp_max":270,"tray_type":"PETG"}}
  then           {"print":{"sequence_id":"25","command":"extrusion_cali_sel","ams_id":0,"slot_id":2,"tray_id":2,"cali_idx":-1,"filament_id":"GFG99","nozzle_diameter":"0.4"}}
outside is empty {"print":{"sequence_id":"28","command":"ams_filament_setting","ams_id":255,"slot_id":0,"tray_id":254,"tray_info_idx":"","setting_id":"","tray_color":"FFFFFFFF","nozzle_temp_min":0,"nozzle_temp_max":0,"tray_type":""}}
dry              {"print":{"sequence_id":"26","command":"ams_filament_drying","ams_id":0,"zone_id":0,"mode":1,"filament":"PLA","temp":45,"duration":12,"humidity":0,"rotate_tray":true,"cooling_temp":45,"close_power_conflict":false}}
stop drying      {"print":{"sequence_id":"27","command":"ams_filament_drying","ams_id":0,"zone_id":0,"mode":0,"filament":"","temp":0,"duration":0,"humidity":0,"rotate_tray":false,"cooling_temp":0,"close_power_conflict":false}}
```

What is easy to get wrong:

- The light is sent twice, for `chamber_light` and for `chamber_light2`.
- `fan_index` is the fan's id in the report divided by 16: 1 part, 2 left side, 10 right side, 3 exhaust.
- `mode` of a move is 1 for 10 mm and 0 for 1 mm. The axis of the bed is `Z`.
- For an AMS slot `target` is $4 \cdot \text{ams\_id} + \text{slot\_id}$. For a spool outside, `ams_id` and `target` are both 255 (right) or both 254 (left).
- `duration` is in hours.

Four commands have a second form for printers that do not know the first. A flag in the report decides:

| If this is missing | Instead of | Send as `{"command":"gcode_line","param":"…"}` |
| --- | --- | --- |
| `fun`, bit 39 | `set_bed_temp` | `M140 S60\n` |
| `fun`, bit 32 | `back_to_center` | `G28 \n` |
| `fun`, bit 38 | `xyz_ctrl` | `M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 X10.0 F3000\nM1002 pop_ref_mode\nM211 R\n`, with `F600` for the bed |
| `device.airduct` | `set_fan` | `M106 P2 S179\n`, P as `fan_index`, S from 0 to 255 |

### When a command has worked

The reply alone says little. SPOOL waits until the report shows the effect:

| Command | Done when the report shows | Within |
| --- | --- | --- |
| Pause, resume | `gcode_state` changed | 20 s |
| Stop, start | `gcode_state` changed, and for a start `subtask_name` is the new file | 30 s |
| Skip a part | `s_obj` holds its number | 10 s |
| Light, speed, heat, fans, air path | The new value, or the new target | 5 s |
| Home | `home_flag`, bits 0 to 2 were seen clear and are all set again | 90 s |
| Move, push, pull | The reply says `success`. The printer reports no position | 10 s |
| Load, unload | `ams_status` changes within 15 s. The nozzle's `snow` names the new spool at the end | 5 min without a change counts as failed |
| It came out, try again | The reply says `success`, and the printer no longer asks | 30 s |
| Read the chip | The slot's bit in `ams.tray_read_done_bits` was seen clear and is set again | 60 s |
| Spool details, nothing outside | The place shows them, or shows no spool | 10 s |
| Dry, stop drying | `dry_time` is above 0, or 0 again | 15 s |

If the time passes, it asks for a complete report once and decides with that. A reply counts as success only if its `result` is missing, empty or `success` and its `errno` is not negative.

## Starting a print

The file has to be on the USB stick. SPOOL copies it there, asks the printer for its size and compares, and then sends:

```json
{"print":{"sequence_id":"1107","command":"project_file","param":"Metadata/plate_1.gcode","url":"ftp:///hinge-bracket.gcode.3mf","file":"","md5":"","subtask_name":"hinge-bracket","project_id":"0","profile_id":"0","task_id":"0","subtask_id":"0","bed_type":"auto","bed_leveling":true,"bed_levelling":true,"flow_cali":false,"vibration_cali":false,"layer_inspect":false,"timelapse":true,"use_ams":true,"ams_mapping":[0,-1],"ams_mapping2":[{"ams_id":0,"slot_id":0},{"ams_id":255,"slot_id":0}]}}
```

`ams_mapping` and `ams_mapping2` have one entry for each filament of the file, in the order of their numbers. The first holds $4 \cdot \text{ams\_id} + \text{slot\_id}$, and -1 for a spool outside or a filament that this plate does not use. The second holds the unit and the slot: `{255, 0}` is outside right, `{254, 0}` outside left, `{255, 255}` not used. In the example filament 1 comes from slot 1, and filament 2 from the spool outside on the right.

`vibration_cali` is always false, as in the maker's own program. `layer_inspect` is false because this model cannot do it.

## Copying files

The FTPS server has four habits that ordinary libraries stumble over:

1. The connection is encrypted from the first byte.
2. The data connection has to resume the TLS session of the control connection, or it is refused.
3. The printer can end a transfer without the proper farewell of TLS. SPOOL reads the final answer on the control connection and checks the size on the stick.
4. It serves one client at a time.

The commands are `USER`, `PASS`, `PBSZ`, `PROT P`, `TYPE I`, `PASV`, `STOR`, `RETR`, `LIST`, `SIZE`, `DELE` and `QUIT`.

Before a print starts, the number of bytes sent and the size on the stick must both match the sliced file. Some printers answer `426` even after the last byte. SPOOL accepts that answer only if the size on the stick also changed. Otherwise an older file of the same size could pass the check. If the printer refuses a replacement, the old file stays on the stick.

Timelapses lie in `/timelapse`, with small pictures in `/timelapse/thumbnail`. At 85 % full the printer removes old videos by itself. Without the internet its clock is wrong, so the date in a video's name says nothing.

## A sliced file

A `.gcode.3mf` is a ZIP archive. SPOOL never unpacks it as a whole, and reads only these entries, each up to 64 MB and pictures up to 4 MB:

| Entry | What it says |
| --- | --- |
| `Metadata/slice_info.config`, XML | For each `<plate>`: `index`, `prediction` in seconds, `weight`, `printer_model_id`, `nozzle_diameters` (left first), `filament_maps` (one number for each filament, 1 left, 2 right), `timelapse_type` (-1: this file has none), `label_object_enabled` (without it no part can be skipped). Its `<filament id type color used_g>` and `<object identify_id name skipped>` |
| `Metadata/plate_<n>.png` | The picture |
| `Metadata/top_<n>.png` | The picture from above |
| `Metadata/pick_<n>.png` | A map of the parts. The colour of a pixel is the number of the part under it, with red as the lowest byte: $\text{id} = R + 256\,G + 65536\,B$ |
| `Metadata/project_settings.config`, JSON | `layer_height` |
| `Metadata/plate_<n>.gcode` | Only that it exists. Without it the file is not sliced |

`printer_model_id` of the X2D is `N6`. SPOOL refuses every other one, files larger than 1 GB, and files that are not sliced.

## The camera

The picture is at `rtsps://bblp:<access code>@<printer>:322/streaming/live/1`, in H.264 as far as it is known. SPOOL passes on H.265 as well. It is only there while "LAN Only Liveview" is on. One report names port 3000 with a protocol of its own instead.

## Sources

- The [user manual of the X2D](https://csm.bblcdn.com/hub/7c58718aaa2e40edab56efb87419a96a.pdf): the first setup and what can be skipped, LAN Only and Developer Mode, the USB stick, conditions for drying, which AMS inlet belongs to which nozzle.
- [Bambu Studio](https://github.com/bambulab/BambuStudio), the maker's own program and open source: the settings of this model, the commands for two nozzles and their flags, the packed numbers, what is sent when a print starts.
- [ha-bambulab](https://github.com/greghesp/ha-bambulab): the fields of the report, the texts of the messages, Liveview, and what needs Developer Mode.
- [bambu-lan](https://github.com/canndurmaz/bambu-lan): starting a print, the camera, and the habits of the file transfer.
- [An owner's report on the X2D in LAN Only mode](https://robig.net/blog/posts/connect-to-bambulab-x2d-on-lan-only-mode/): that it works with other programs, that it needed the internet once, and port 3000.
- [OrcaSlicer](https://github.com/OrcaSlicer/OrcaSlicer): how it sends to an OctoPrint address, the entries of a sliced file, and the profile of the X2D.

SPOOL contains no code of theirs. The texts of the messages are fetched when a package is built, see the notices in each package.
