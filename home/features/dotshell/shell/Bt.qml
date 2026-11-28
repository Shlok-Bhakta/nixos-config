pragma Singleton
import Quickshell
import Quickshell.Bluetooth
import QtQuick

Singleton {
    id: root

    readonly property BluetoothAdapter adapter: Bluetooth.defaultAdapter
    readonly property bool present: Theme.demo || adapter !== null
    readonly property bool on: Theme.demo || (adapter?.enabled ?? false)
    readonly property bool scanning: adapter?.discovering ?? false
    // [{ name, connected, battery (0-1, or -1), device }], connected first.
    readonly property var devices: Theme.demo ? demoDevices : Bluetooth.devices.values.filter(d => d.paired || d.connected || root.scanning).map(d => ({
            name: d.name || d.deviceName || d.address,
            connected: d.connected,
            battery: d.batteryAvailable ? d.battery : -1,
            device: d
        })).sort((a, b) => (b.connected - a.connected) || a.name.localeCompare(b.name)).slice(0, 8)
    readonly property int connected: devices.filter(d => d.connected).length

    readonly property var demoDevices: [
        { name: "Headphones", connected: true, battery: 0.8, device: null }, { name: "Keyboard", connected: true, battery: 1, device: null },
        { name: "Mouse", connected: false, battery: -1, device: null }, { name: "Phone", connected: false, battery: -1, device: null }
    ]

    function toggle() {
        if (adapter)
            adapter.enabled = !adapter.enabled;
    }
    function toggleScan() {
        if (adapter)
            adapter.discovering = !adapter.discovering;
    }
    function toggleDevice(row) {
        if (!row.device)
            return;
        if (row.connected)
            row.device.disconnect();
        else if (row.device.paired)
            row.device.connect();
        else
            row.device.pair();
    }
}
