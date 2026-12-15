Pod::Spec.new do |s|
  s.name = 'NotatnikCore'
  s.version = '0.1.0'
  s.summary = 'Local Notatnik engine for Expo'
  s.author = 'Notatnik'
  s.license = { :type => 'Private' }
  s.homepage = 'https://github.com/sioodmy/notatnik'
  s.source = { :git => 'https://github.com/sioodmy/notatnik.git' }
  s.platform = :ios, '15.1'
  s.swift_version = '5.9'
  s.static_framework = true
  s.dependency 'ExpoModulesCore'

  s.source_files = 'NotatnikCoreModule.swift', 'DictationAudio.swift', 'NotatnikBridge.h'
  s.public_header_files = 'NotatnikBridge.h'
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES' }
  s.vendored_libraries = 'libnotatnik_mobile.a'
  s.frameworks = 'Security'
  s.libraries = 'iconv'
end
