# Feature flags

Flags are rows in the table `feature_flags`, read once a minute by the gateway. A flag has an owner and an end date. When the end date passes, the build prints a warning until the flag is removed.

Current flags: `night_mode` (Juno), `bulk_assign` (Tess), `pilot_sms_v2` (Bram).
