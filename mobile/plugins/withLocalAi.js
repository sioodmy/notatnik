const { withGradleProperties, withDangerousMod } = require('@expo/config-plugins');
const fs = require('node:fs');
const path = require('node:path');

const PROGUARD_RULES = `
# Local on-device AI runtimes (Gemma 3 1B, Whisper, Piper / Sherpa-ONNX)
-keep class com.rnllama.** { *; }
-keep class com.rnwhisper.** { *; }
-keep class com.sherpaonnx.** { *; }
-keep class com.k2fsa.sherpa.onnx.** { *; }
`;

module.exports = function withLocalAi(config) {
  config = withGradleProperties(config, cfg => {
    const upsert = (key, value) => {
      const existing = cfg.modResults.find(item => item.type === 'property' && item.key === key);
      if (existing) existing.value = value;
      else cfg.modResults.push({ type: 'property', key, value });
    };
    // NotatnikCoreModule decodes audio natively via MediaCodec/AVFoundation, so skip FFmpeg bloat.
    upsert('sherpaOnnxDisableFfmpeg', 'true');
    return cfg;
  });

  config = withDangerousMod(config, [
    'android',
    async cfg => {
      const proguard = path.join(cfg.modRequest.platformProjectRoot, 'app', 'proguard-rules.pro');
      if (fs.existsSync(proguard)) {
        const current = fs.readFileSync(proguard, 'utf8');
        if (!current.includes('com.rnllama.**')) {
          fs.writeFileSync(proguard, `${current.trimEnd()}\n${PROGUARD_RULES}`);
        }
      }
      return cfg;
    },
  ]);

  return config;
};
