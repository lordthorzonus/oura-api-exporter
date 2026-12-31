use crate::config::Person;
use crate::domain::ring::RingBattery;
use crate::exporters::mqtt::sensor::{BinarySensorDeviceClass, Group, Observed, Sensor, rfc3339};

impl Group for RingBattery {
    const NAME: &'static str = "ring";
    const OBSERVED: Observed = Observed::MeasuredAt;

    fn observed(&self) -> String {
        rfc3339(self.timestamp)
    }

    fn sensors(_: &Person) -> Vec<Sensor<RingBattery>> {
        vec![
            Sensor::battery("ring_battery", "Ring battery", |r: &RingBattery| {
                Some(r.level)
            })
            .diagnostic(),
            Sensor::binary(
                "ring_charging",
                "Ring charging",
                BinarySensorDeviceClass::BatteryCharging,
                |r: &RingBattery| r.charging,
            )
            .diagnostic(),
            Sensor::binary(
                "ring_in_charger",
                "Ring in charger",
                BinarySensorDeviceClass::Plug,
                |r: &RingBattery| r.in_charger,
            )
            .diagnostic(),
        ]
    }
}
