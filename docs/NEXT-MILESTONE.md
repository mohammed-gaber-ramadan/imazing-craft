# Separate roadmap capabilities

The first release uses read-only WPD for exposed media. Actual album membership is now read from WPD references where available or a user-selected unencrypted Apple backup Photos catalog. Validate this against a real device backup across supported iOS schemas. Conversion needs a tested derivative workflow and codec/license review; it remains unavailable.

Local backup exploration is a separate capability: open a user-selected Apple Devices/iTunes backup folder, read backup metadata and manifests, then implement one real data export before expanding to contacts, messages and attachments. Encrypted backups require the password supplied by the user. Ordinary media folders must never be presented as backups.

Backup creation and restore require separate evaluation and explicit confirmation for device-changing operations. They are outside this read-only release. A different integration may be needed for each roadmap capability; none is claimed implemented or validated.
