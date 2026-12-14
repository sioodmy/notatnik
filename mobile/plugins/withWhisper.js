const { withDangerousMod } = require('@expo/config-plugins');
const fs = require('node:fs');
const path = require('node:path');

const PROGUARD_RULES = `
# Local on-device Whisper transcription runtime
-keep class com.rnwhisper.** { *; }
`;

module.exports = function withWhisper(config) {
  return withDangerousMod(config, [
    'android',
    async cfg => {
      const proguard = path.join(cfg.modRequest.platformProjectRoot, 'app', 'proguard-rules.pro');
      if (fs.existsSync(proguard)) {
        const current = fs.readFileSync(proguard, 'utf8');
        if (!current.includes('com.rnwhisper.**')) {
          fs.writeFileSync(proguard, `${current.trimEnd()}\n${PROGUARD_RULES}`);
        }
      }
      return cfg;
    },
  ]);
};
