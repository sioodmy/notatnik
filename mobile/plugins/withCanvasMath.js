const { IOSConfig, withXcodeProject } = require('@expo/config-plugins');
const path = require('node:path');
const buildCanvasMathAssets = require('./canvasMathAssets');

module.exports = function withCanvasMath(config) {
  return withXcodeProject(config, async cfg => {
    const project = cfg.modResults;
    const target = project.getFirstTarget();
    const projectName = IOSConfig.XcodeUtils.getProjectName(cfg.modRequest.projectRoot);
    const group = project.findPBXGroupKey({ name: projectName }) ?? project.findPBXGroupKey({ path: projectName });
    if (!group) throw new Error('Could not find the iOS app group for Canvas Math.');

    const mathFolder = path.posix.join(projectName, 'CanvasMath');
    await buildCanvasMathAssets(path.join(cfg.modRequest.platformProjectRoot, mathFolder));
    if (!project.hasFile(mathFolder)) {
      project.addResourceFile(mathFolder, { target: target.uuid, lastKnownFileType: 'folder' }, group);
    }
    return cfg;
  });
};
