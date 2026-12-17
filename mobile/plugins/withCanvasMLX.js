const { IOSConfig, withAppDelegate, withPodfileProperties, withXcodeProject } = require('@expo/config-plugins');
const fs = require('node:fs');
const path = require('node:path');
const buildCanvasMathAssets = require('./canvasMathAssets');

const packages = [
  ['https://github.com/ml-explore/mlx-swift-lm', '3.32.3', ['MLXVLM', 'MLXLMCommon']],
  ['https://github.com/ml-explore/mlx-swift', '0.32.3', ['MLX', 'MLXNN']],
  ['https://github.com/huggingface/swift-transformers', '1.3.0', ['Tokenizers']],
];

function addPackage(project, target, root, url, version, products) {
  const objects = project.hash.project.objects;
  const references = (objects.XCRemoteSwiftPackageReference ??= {});
  const dependencies = (objects.XCSwiftPackageProductDependency ??= {});
  let id = Object.keys(references).find(key => references[key].repositoryURL === `"${url}"`);
  if (!id) {
    id = project.generateUuid();
    references[id] = {
      isa: 'XCRemoteSwiftPackageReference',
      repositoryURL: `"${url}"`,
      requirement: { kind: 'exactVersion', version },
    };
    (root.packageReferences ??= []).push({ value: id, comment: url.split('/').pop() });
  }
  const frameworks = project.pbxFrameworksBuildPhaseObj(target.uuid);
  const links = (target.firstTarget.packageProductDependencies ??= []);
  for (const product of products) {
    if (links.some(link => dependencies[link.value]?.productName === product)) continue;
    const productId = project.generateUuid();
    links.push({ value: productId, comment: product });
    dependencies[productId] = { isa: 'XCSwiftPackageProductDependency', package: id, productName: product };
    const build = project.generateUuid();
    project.pbxBuildFileSection()[build] = { isa: 'PBXBuildFile', productRef: productId };
    frameworks.files.push({ value: build, comment: `${product} in Frameworks` });
  }
}

module.exports = function withCanvasMLX(config) {
  // MLX Swift requires iOS 17. Keep the new deployment target consistent
  // between the generated app and its CocoaPods workspace.
  config = withPodfileProperties(config, cfg => {
    cfg.modResults['ios.deploymentTarget'] = '17.0';
    return cfg;
  });
  config = withAppDelegate(config, cfg => {
    const source = cfg.modResults.contents;
    if (!source.includes('CanvasMLX.install()')) {
      const anchor = /(didFinishLaunchingWithOptions[\s\S]*?\) -> Bool \{)/;
      if (!anchor.test(source)) throw new Error('Could not register the canvas MLX runtime in AppDelegate.');
      cfg.modResults.contents = source.replace(anchor, '$1\n    CanvasMLX.install()');
    }
    return cfg;
  });
  config = IOSConfig.XcodeProjectFile.withBuildSourceFile(config, {
    filePath: 'CanvasMLX.swift',
    contents: fs.readFileSync(path.join(__dirname, 'ios', 'CanvasMLX.swift'), 'utf8'),
    overwrite: true,
  });
  return withXcodeProject(config, async cfg => {
    const project = cfg.modResults;
    const target = project.getFirstTarget();
    const root = project.getFirstProject().firstProject;
    for (const configuration of Object.values(project.pbxXCBuildConfigurationSection())) {
      if (configuration?.buildSettings?.IPHONEOS_DEPLOYMENT_TARGET) {
        configuration.buildSettings.IPHONEOS_DEPLOYMENT_TARGET = '17.0';
      }
    }
    for (const [url, version, products] of packages) addPackage(project, target, root, url, version, products);

    const adapter = 'glm-ocr-pl-lora.safetensors';
    const projectName = IOSConfig.XcodeUtils.getProjectName(cfg.modRequest.projectRoot);
    const group = project.findPBXGroupKey({ name: projectName }) ?? project.findPBXGroupKey({ path: projectName });
    if (!group) throw new Error('Could not find the iOS app group for the GLM-OCR adapter.');
    fs.copyFileSync(path.resolve(__dirname, '..', '..', 'desktop', 'sheet', 'ocr_data', adapter),
      path.join(cfg.modRequest.platformProjectRoot, projectName, adapter));
    const resourcePath = path.posix.join(projectName, adapter);
    if (!project.hasFile(resourcePath)) {
      project.addResourceFile(resourcePath, { target: target.uuid, lastKnownFileType: 'file' }, group);
    }
    const mathFolder = path.posix.join(projectName, 'CanvasMath');
    await buildCanvasMathAssets(path.join(cfg.modRequest.platformProjectRoot, mathFolder));
    if (!project.hasFile(mathFolder)) {
      project.addResourceFile(mathFolder, { target: target.uuid, lastKnownFileType: 'folder' }, group);
    }
    return cfg;
  });
};
