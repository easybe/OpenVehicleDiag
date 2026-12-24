# VW ID.3 support requirements

This document lists what OpenVehicleDiag (OVD) needs to diagnose a VW ID.3. The ID.3 is a battery electric vehicle on the MEB platform. Its requirements differ from those of combustion vehicles such as the T6 (see [t6.md](t6.md)).

## What works today

These functions need no extra data:

- Diagnostic scanner. Finds ECUs on the diagnostic CAN bus at 500 kbit/s with 11-bit IDs only.
- Manual KWP2000 and UDS sessions. Read and clear DTCs and send raw requests. Results are shown as raw hex.
- CAN tracer.

The OBD-II window is of little use. The ID.3 has no combustion engine, so most emissions-related OBD-II data does not exist. Check which OBD-II PIDs the vehicle answers, if any.

Everything else needs an ECU description in the OVD JSON format (see [SCHEMA.md](SCHEMA.md)) and the code changes listed below.

## Hardware

One of:

- A J2534 adapter, e.g. a Macchina M2.
- A SocketCAN interface on Linux, connected to OBD-II pins 6 (CAN-H) and 14 (CAN-L).
- A [MacCAN adapter](app_rust/README.md#platform-support) on macOS, e.g. a Kvaser Leaf, connected to the same pins.

The scanner refuses to start below 11.7 V on the 12 V battery, if the adapter can measure the voltage. The ID.3 charges its 12 V battery from the high-voltage battery only while the vehicle is switched on. Keep the vehicle switched on, or use a battery charger, during long sessions.

## Vehicle information

For the vehicle being diagnosed:

- VIN.
- Model year.
- Software version of the vehicle, e.g. 3.x. Over-the-air updates change ECU software, so ECU variants change over the life of a vehicle.
- High-voltage battery size, e.g. 45, 58 or 77 kWh.
- Motor and drive variant.
- Equipment list (PR codes). This decides which ECUs are installed and how they are coded.

## Information per ECU

Collect the following for every ECU found. One JSON file describes one ECU.

Expected ECUs of interest include the drive electronics (address 51), the battery management (address 8C), the high-voltage charger (address C6), the climate control (address 08) and the gateway (address 19). Confirm the actual list with a scan.

### Connection

These values go into the `connections` section of the JSON:

- VW address word.
- Request CAN ID (`send_id`) and response CAN ID (`recv_id`).
- Bus speed (`baud`).
- 11-bit or 29-bit CAN IDs (`ext_can_addr`).
- ISO-TP block size and STmin.
- Diagnostic protocol (`server_type`). This is expected to be UDS for all ECUs.

Some MEB ECUs may use 29-bit CAN IDs. The OVD scanner only probes 11-bit IDs, so it does not find these ECUs. Record CAN traffic with the CAN tracer while another tool talks to the vehicle to find their IDs.

Check whether the vehicle offers diagnostics over IP (DoIP, ISO 13400) on the OBD-II Ethernet pins. OVD does not support DoIP.

### Identification

Read these data identifiers with UDS service 0x22 and save the raw responses:

| DID    | Content                          |
|--------|----------------------------------|
| 0xF187 | VW spare part number             |
| 0xF189 | Software version                 |
| 0xF191 | Hardware part number             |
| 0xF1A3 | Hardware version                 |
| 0xF197 | System name                      |
| 0xF19E | ASAM/ODX file identifier         |
| 0xF1A2 | ASAM/ODX file version            |
| 0xF190 | VIN                              |

The ODX file identifier (0xF19E) and its version (0xF1A2) identify the ECU variant. They are needed to match an ECU to the right JSON variant. Record them again after each software update of the vehicle.

### Diagnostic data

For each ECU variant:

- DTCs (`errors`). The 3-byte UDS DTC number, its text, and the layout of its extended data records (`envs`).
- Measured values (`downloads`). The DID, the position and length of each value in the response, its unit, and the conversion formula. For the battery management, this includes cell voltages, cell temperatures, state of charge and state of health.
- Adaptations (`adjustments`). The DID, the value format, the allowed range, and the required diagnostic session.
- Coding. The layout of the long coding (DID 0x0600), i.e. which bits and bytes enable which function.
- Output tests (`actuations`). The routine or I/O control ID, its parameters, and the safe value range.
- Routines (`functions`), e.g. battery balancing or charger tests.
- Security access. The access level and the seed/key algorithm or login code needed before adaptations, coding and some routines.

## DTC texts

OVD reads DTCs from any UDS ECU with service 0x19, subfunction 0x02. Without a JSON file, it shows each DTC as 6 hex digits and "UNKNOWN ERROR". Displaying the text needs the items below.

### DTC format

A UDS DTC is 3 bytes. VW tools and generic testers show it in SAE J2012 format, e.g. `B137A31`. OVD shows the raw bytes, e.g. `937A31`. The two formats convert as follows:

- Bits 7 and 6 of the first byte give the letter: `00` = P, `01` = C, `10` = B, `11` = U.
- Bits 5 and 4 of the first byte give the first digit (0 to 3).
- Bits 3 to 0 of the first byte and the second byte give the next three hex digits.
- The third byte is the failure type, e.g. `31` for "no signal" or `00` for no subtype.

Example: `B137A31` is `0x93 0x7A 0x31`.

### Climate control DTCs

The following DTCs were read from the climate control ("Klimaautomatik 4.3") of an ID.3 Pro (150 kW, motor code EBJC) with a Bosch KTS 350. They serve as the first test case.

| SAE code  | Raw bytes | Text (German, as shown by the tester)                      | Text (English)                                       |
|-----------|-----------|------------------------------------------------------------|------------------------------------------------------|
| `B137A31` | `937A31`  | Luftgüte-/Luftfeuchte-Sensor außen, Kein Signal            | Outside air quality/humidity sensor, no signal       |
| `U124400` | `D24400`  | Sensor Kohlendioxidgehalt Innenraum, Keine Kommunikation   | Interior carbon dioxide sensor, no communication     |
| `U046C00` | `C46C00`  | Kältemittelkompressor (elektrisch), Signal unplausibel     | Refrigerant compressor (electric), implausible signal |
| `U103C00` | `D03C00`  | Kältemittelkompressor, Signal unplausibel                  | Refrigerant compressor, implausible signal           |

The raw bytes are converted from the SAE codes and have not been checked against an OVD readout yet.

### Required information

For each ECU whose DTC texts should be shown:

- Request and response CAN IDs. For the climate control, the usual VW IDs for address 08 are `0x746` and `0x7B0`. Confirm them with a scan.
- The identification DIDs listed above, to create the ECU variant.
- For each DTC, the 3-byte number, a summary and a description. Collect them from readouts with other testers, as in the table above. Each new DTC that shows up on the vehicle is added the same way.

The DTC entries go into the `errors` section of the variant:

```json
{
  "error_name": "B137A31",
  "summary": "Outside air quality/humidity sensor",
  "description": "No signal",
  "envs": []
}
```

### Required code changes

- DTC format. `read_errors()` in `app_rust/src/commapi/protocols/uds/mod.rs` formats the DTC as raw hex (`{:06X}`). It has to produce the SAE format instead, so the display matches other testers and the JSON can use SAE codes. Without this change, `error_name` must end in the raw hex, e.g. `B137A31 (937A31)`.
- Variant detection and the unknown variant crash (items 1 and 2 under "Code changes in OVD"). The JSON session cannot be opened for a VW ECU before these are fixed.
- The manual UDS session does not load JSON files. DTC texts are only shown in a JSON session.

## Gateway protection

The ID.3 gateway uses VW's component protection for diagnostics (SFD, "Schutz Fahrzeug Diagnose"). Reading DTCs and measured values works without it. Writing, i.e. coding, adaptations and some output tests, is blocked until the ECU is unlocked with a token from VW's online server. OVD cannot obtain such a token. Write functions are therefore limited to what works without SFD unlocking.

## High-voltage safety

Output tests and routines on the drive electronics, the battery management and the charger act on the high-voltage system. Only offer them in the JSON with clear warnings, and only run them with the required high-voltage qualification.

## Data sources

VW keeps this data in ODX/PDX files that ship with ODIS. These files are proprietary and licensed. Do not add them, or data converted from them, to this repository. The SMR parser was removed after a DMCA takedown notice, see the [README](README.md).

Possible sources:

- Measurements on the vehicle with the CAN tracer and manual sessions, compared against a known tool.
- Public information, e.g. repair manuals, forum posts and open source projects that read MEB battery data.
- A third-party tool's label files, only if their license allows reuse.

## Code changes in OVD

The following changes are needed before a VW JSON file is usable:

1. Variant detection. `read_variant_id()` in `app_rust/src/commapi/protocols/uds/read_data.rs` reads DID 0xF100, which is Mercedes-specific. VW ECUs need a match on 0xF19E and 0xF187. The schema's `vendor_id` is a 2-byte integer and cannot hold these strings. The pattern needs a string field.
2. Unknown variant crash. In `app_rust/src/windows/diag_session/json_session.rs`, the session falls back to the first variant if no pattern matches. The following `find(...).unwrap()` then panics. This happens for every VW ECU until item 1 is done.
3. ECU info page. It only reads identification data over KWP2000. UDS ECUs need the DIDs listed above.
4. DTC matching. DTCs are matched with `error_name.ends_with()` against the 6-digit hex DTC number, e.g. `937A31`. See "DTC texts" for the change to the SAE format.
5. Adjustments and actuations. The JSON session currently loads only `downloads`. Adjustments, actuations and functions are not wired up.
6. Security access. There is no UDS service 0x27 handling with a seed/key algorithm.
7. Coding. Writing the long coding with service 0x2E and a bit-level coding editor is not implemented.
8. Data formats. `ScaleLinear`, `RatFunc`, `ScaleRatFunc` and `TableInterpretation` are not implemented. Some VW measured values may need them.
9. 29-bit scanning. The diagnostic scanner only probes 11-bit IDs up to 0x7FF. It needs a 29-bit mode if the ID.3 uses 29-bit diagnostic IDs.
10. DoIP. Only needed if some ECUs are reachable over DoIP only.

## First steps

1. Run the diagnostic scanner on the ID.3 and save the report. Record CAN traffic in parallel to spot 29-bit IDs.
2. Read the identification DIDs from every ECU found.
3. Fix items 1 and 2 above.
4. Write a JSON file for the climate control (address 08) with the DTCs listed under "DTC texts". Check that OVD shows the same DTCs and texts as the Bosch KTS 350.
5. Write a JSON file for the battery management (address 8C) with its DTCs and a few measured values, e.g. state of charge and cell voltages.
6. Test it on the vehicle, then continue with the other ECUs.
