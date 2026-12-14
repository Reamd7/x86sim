# Bluetooth LE with virtual peripherals

Apple's simulators have no Bluetooth: an app's `CBCentralManager` reports `.unsupported`. x86Sim can give a phone a
Bluetooth LE radio with virtual peripherals, so an app's central code (scan, connect, discover, read, write,
subscribe, disconnects) runs as on an iPhone. Guest side `host/bluetoothsim/bluetoothsim.m` (the
`com.x86sim.bluetoothsim` job, iOS); host side `x86sim bluetooth` (`tools/launcher/core/src/bin/ctl_parts/bluetooth.rs`).

## How the app gets there

MobileGestalt answers `bluetooth` true in the simulator (the device type's capabilities), so CoreBluetooth's
`-[CBXpcConnection initWithDelegate:queue:options:sessionType:]` connects to bluetoothd's
`com.apple.server.bluetooth.le.att.xpc`. No simulator runs bluetoothd: the connection is invalid at once and
`-[CBManager xpcConnectionIsInvalid]` sets the state to `.unsupported`. `com.x86sim.bluetoothsim` has that Mach
service (on demand: the first `CBManager` starts it) and answers with bluetoothd's messages. Nothing in the app or its
frameworks is changed.

The job runs only on a device with the `bluetooth` feature (off by default; `x86sim bluetooth add` or `on` turns it on,
from the next start). Without it the service does not exist and every `CBManager` is `.unsupported`, as in Apple's
simulators. With it the job runs from the boot on: rapportd, sharingd and locationd connect to it at boot (34 MB RSS).

## Files

Everything is in the device's data folder, `<device>/data/x86sim-bluetooth/` (the job's
`SIMULATOR_SHARED_RESOURCES_DIRECTORY`):

```
power               "off": CBManager.state .poweredOff; else (or no file) .poweredOn
peripherals/*.json  one virtual peripheral each (x86sim bluetooth add / remove)
commands/*.json     {"peripheral", "characteristic", "value"}: a notification to send (x86sim bluetooth notify)
log.jsonl           what apps did, one JSON object per line: t, event, app, pid, peripheral, characteristic,
                    value (hex), result (x86sim bluetooth log)
status.json         clients, what they scan for, connections and subscriptions now (x86sim bluetooth list)
```

The launcher writes each file under a temporary name and renames it. The job looks at the folder through a Linux
inotify watch (Darling processes can make Linux system calls: `svc #0xfffe`), or every 0.5 s when the user has no
inotify instance left (`fs.inotify.max_user_instances`, 128 by default).

## A peripheral

```json
{
  "name": "HeartSim",
  "identifier": "82C3ADF1-2979-58CF-B51A-A1A53A8CE523",
  "rssi": -48,
  "connectable": true,
  "advertisement": { "localName": "HeartSim", "serviceUUIDs": ["180D"], "manufacturerData": "4c00",
                     "serviceData": { "180D": "01" }, "txPowerLevel": 4 },
  "services": [
    { "uuid": "180D", "primary": true, "characteristics": [
      { "uuid": "2A37", "properties": ["notify"], "value": "0048",
        "notify": { "interval": 1.0, "values": ["0048", "004c", "0050"] } },
      { "uuid": "2A38", "properties": ["read"], "value": "01" },
      { "uuid": "2A39", "properties": ["write", "writeWithoutResponse"],
        "descriptors": [{ "uuid": "2901", "value": { "text": "Control point" } }] } ] },
    { "uuid": "180A", "characteristics": [ { "uuid": "2A29", "properties": ["read"], "value": { "text": "x86Sim" } } ] }
  ]
}
```

- Only `name` is required. `identifier` (`CBPeripheral.identifier`) defaults to a UUID made from the name, the same
  every time; `rssi` to -50; `connectable` to true (false: a connection waits forever, as with a non-connectable
  advertiser); the advertised service UUIDs to the primary services; `localName` to `name`.
- UUIDs: 16-bit (`180D`), 32-bit, or 128-bit; 128-bit ones on the Bluetooth base UUID are shortened, as `CBUUID` does.
- `properties`: `broadcast`, `read`, `writeWithoutResponse`, `write`, `notify`, `indicate`,
  `authenticatedSignedWrites`, `extendedProperties` (default `["read"]`).
- Values: hex (`"0a1b"`), `{"text": "..."}` (UTF-8), `{"hex": "..."}`, `{"base64": "..."}`.
- A characteristic that notifies or indicates gets its Client Characteristic Configuration descriptor (2902), as on a
  device. `notify` is a stream: while an app subscribes, the next value every `interval` seconds (cycling).
- What an app writes becomes the characteristic's value: a later read (or notification) gives it.
- Reading a characteristic without `read` fails with ATT "read not permitted" (`CBATTError.readNotPermitted`), writing
  without `write` / `writeWithoutResponse` with "write not permitted".

Changing a file changes the peripheral at once (same identifier: connections stay). Removing it disconnects every app
connected to it (`CBError.peripheralDisconnected`); adding one shows it to apps scanning and completes connections
waiting for it. `x86sim bluetooth off` disconnects everything and reports `.poweredOff`.

## Wire format

CoreBluetooth 2701.7.1 (iOS 27.2 simulator runtime). Every message is an XPC dictionary `{kCBMsgId: int64, kCBMsgArgs:
dictionary}`; the ids are the indexes of CoreBluetooth's `kXpcMsgNames` table. UUIDs of services and characteristics
travel as `CBUUID.data`, peripheral identifiers as XPC UUIDs, numbers as int64.

| app -> job | job -> app |
| --- | --- |
| CheckIn 1 {kCBMsgArgName, kCBMsgArgType, kCBMsgArgOptions} | ReadyForTCC 3 {kCBMsgArgRequiresTCC: false} |
| TCCDone 4 (the simulator's CoreBluetooth skips TCC) | StateUpdated 6 {kCBMsgArgState} |
| Scan 77 {kCBMsgArgUUIDs, kCBMsgArgOptions (kCBScanOptionAllowDuplicates)}, StopScan 79 | PeripheralDiscovered 92 {kCBMsgArgDeviceUUID, kCBMsgArgName, kCBMsgArgRssi, kCBMsgArgAdvertisementData} |
| ConnectPeripheral 80, CancelPeripheralConnection 81 {kCBMsgArgDeviceUUID} | PeripheralConnectionCompleted 93 {kCBMsgArgResult, kCBMsgArgATTMTU}, PeripheralDisconnectionCompleted 95 {kCBMsgArgResult} |
| PeripheralDiscoverServices 193 {kCBMsgArgUUIDs} | PeripheralServicesDiscovered 198 {kCBMsgArgServices: [{kCBMsgArgUUID, kCBMsgArgType, kCBMsgArgServiceStartHandle, kCBMsgArgServiceEndHandle}]} |
| ServiceDiscoverCharacteristics 208 {kCBMsgArgServiceStartHandle, kCBMsgArgServiceEndHandle, kCBMsgArgUUIDs} | ServiceCharacteristicsDiscovered 210 {kCBMsgArgCharacteristics: [{kCBMsgArgUUID, kCBMsgArgCharacteristicProperties, kCBMsgArgCharacteristicHandle, kCBMsgArgCharacteristicValueHandle}]} |
| CharacteristicDiscoverDescriptors 215 | CharacteristicDescriptorsDiscovered 220 {kCBMsgArgDescriptors: [{kCBMsgArgUUID, kCBMsgArgDescriptorHandle}]} |
| CharacteristicReadValue 211 {kCBMsgArgCharacteristicHandle} | CharacteristicValueUpdated 216 {kCBMsgArgData} (also every notification) |
| CharacteristicWriteValue 212 {kCBMsgArgData, kCBMsgArgType: 0 with response, 1 without} | CharacteristicValueWritten 217; ReadyForUpdates 62 after a write without response |
| CharacteristicNotifyValue 214 {kCBMsgArgState} | CharacteristicValueNotifying 219 {kCBMsgArgState} |
| DescriptorReadValue 221, DescriptorWriteValue 222 {kCBMsgArgDescriptorHandle} | DescriptorValueUpdated 223, DescriptorValueWritten 224 |
| PeripheralReadRSSI 192 | PeripheralRSSIUpdated 197 {kCBMsgArgData: rssi} |
| RetrievePeripheralsWithIdentifiers 69, RetrieveConnectedPeripheralsWithServices 73 (synchronous) | the reply's kCBMsgArgDevices: [{kCBMsgArgDeviceUUID, kCBMsgArgName}] |

Errors are `kCBMsgArgResult` codes, which `+[NSError(CoreBluetooth) errorWithInfo:]` turns into errors: 0 none, 313
`CBError.peripheralDisconnected`, 1000 + an ATT error code (`CBATTErrorDomain`). Attribute handles are GATT handles the
job numbers per peripheral (a service's start and end, a characteristic's declaration and value, each descriptor).

## The app as a peripheral

An app's `CBPeripheralManager` checks in on the same service (`kCBMsgArgType` 1). Its services make it a peripheral that
apps on the phone see while it advertises; their requests go to it:

| app (CBPeripheralManager) -> job | job -> app |
| --- | --- |
| AddService 42 {kCBMsgArgAttributeID, kCBMsgArgUUID, kCBMsgArgType, kCBMsgArgCharacteristics: [{kCBMsgArgAttributeID, kCBMsgArgUUID, kCBMsgArgCharacteristicProperties, kCBMsgArgAttributePermissions, kCBMsgArgData (cached value, or null), kCBMsgArgDescriptors}]} | ServiceAdded 57 {kCBMsgArgAttributeID, kCBMsgArgResult} |
| StartAdvertising 38 {kCBAdvDataLocalName, kCBAdvDataServiceUUIDs}, StopAdvertising 39 | AdvertisingStarted 53, AdvertisingStopped 54 |
| RemoveService 43, RemoveAllServices 44 | |
| (a central reads a characteristic without a cached value) | GetAttribute 58 {kCBMsgArgTransactionID, kCBMsgArgAttributeID, kCBMsgArgOffset, kCBMsgArgDeviceUUID (the central), kCBMsgArgATTMTU} |
| (a central writes) | SetAttributes 59 {kCBMsgArgTransactionID, kCBMsgArgATTWrites: [{kCBMsgArgAttributeID, kCBMsgArgOffset, kCBMsgArgData, kCBMsgArgIgnoreResponse}]} |
| (a central subscribes / unsubscribes or disconnects) | NotificationAdded 60 / NotificationRemoved 61 {kCBMsgArgDeviceUUID, kCBMsgArgAttributeID} |
| RespondToRequest 45 {kCBMsgArgTransactionID, kCBMsgArgData, kCBMsgArgResult (a CBATTError)} | to the central: CharacteristicValueUpdated 216 / ValueWritten 217, result 1000 + the error |
| SendValueNotification 46 {kCBMsgArgUUIDs (centrals, or all), kCBMsgArgData, kCBMsgArgAttributeID} | to the subscribed centrals: 216; to the app: ReadyForUpdates 62 (its next updateValue: returns YES) |

The peripheral's identifier is made from the app's bundle identifier. Unlike a single iPhone, an app sees another
app's advertising on the same phone, and its own.

## Not done

- L2CAP channels, classic Bluetooth (`com.apple.server.bluetooth.classic.xpc`), state restoration.
- tvOS / watchOS / visionOS builds of the job.
- Host Bluetooth (BlueZ) for real devices.
