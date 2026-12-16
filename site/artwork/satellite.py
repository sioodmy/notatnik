import bpy as b, math, sys
from mathutils import Vector as V
from math import sin, cos, pi

b.ops.wm.read_factory_settings(use_empty=True)
sc = b.context.scene
sc.render.engine = "CYCLES"
sc.cycles.samples = 12 if "test" in sys.argv else 48
sc.cycles.max_bounces = 5
sc.cycles.use_denoising = True
sc.render.resolution_x = sc.render.resolution_y = 1000 if "test" in sys.argv else 2700
sc.render.film_transparent = True
sc.render.filepath = sys.argv[-1]
sc.view_settings.view_transform = "AgX"
sc.view_settings.look = "AgX - Medium High Contrast"


def mat(name, color, r, m=1, texture=False):
    a = b.data.materials.new(name)
    a.use_nodes = True
    n = a.node_tree.nodes
    l = a.node_tree.links
    bs = n.get("Principled BSDF")
    v = bs.inputs
    v["Base Color"].default_value = (*color, 1)
    v["Roughness"].default_value = r
    v["Metallic"].default_value = m
    if texture:
        noise = n.new("ShaderNodeTexNoise")
        noise.inputs["Scale"].default_value = 330
        noise.inputs["Detail"].default_value = 3
        bump = n.new("ShaderNodeBump")
        bump.inputs["Strength"].default_value = 0.18
        bump.inputs["Distance"].default_value = 0.00015
        l.new(noise.outputs[0], bump.inputs["Height"])
        l.new(bump.outputs[0], v["Normal"])
    return a


al = mat("aluminium", (0.78, 0.78, 0.77), 0.225, 1, True)
steel = mat("polished", (0.7, 0.69, 0.66), 0.20)
titan = mat("bolts", (0.27, 0.26, 0.25), 0.26)
black = mat("gasket", (0.014, 0.014, 0.014), 0.31, 0.45)
blue = mat("cobalt", (0.012, 0.105, 0.84), 0.32, 0.42)
white = mat("ceramic", (0.83, 0.78, 0.7), 0.24, 0.2)


def obj(m, axis=None, bevel=0):
    o = b.context.object
    o.data.materials.append(m)
    if axis is not None:
        o.rotation_euler = axis.to_track_quat("Z", "Y").to_euler()
    for f in o.data.polygons:
        f.use_smooth = len(f.vertices) < 5
    if bevel:
        mod = o.modifiers.new("machined", "BEVEL")
        mod.width = bevel
        mod.segments = 3
        mod.harden_normals = True
    return o


def cyl(p, d, r, h, m=steel, bev=0.002, seg=64, end=None):
    b.ops.mesh.primitive_cone_add(
        vertices=seg, radius1=r, radius2=r if end is None else end, depth=h, location=p
    )
    return obj(m, d, bev)


def tor(p, d, r, t, m):
    b.ops.mesh.primitive_torus_add(
        major_radius=r,
        minor_radius=t,
        major_segments=256 if r > 0.5 else 48,
        minor_segments=12,
        location=p,
    )
    obj(m, d)


O = V((0, 0, 0))
D = V((-0.625, -0.71, 0.475)).normalized()
U = V((-D.y, D.x, 0)).normalized()
W = D.cross(U)
b.ops.mesh.primitive_uv_sphere_add(segments=256, ring_count=160, radius=1)
obj(al)
for z, r, h, m in [
    (0, 1.012, 0.084, titan),
    (0, 1.026, 0.012, black),
    (0.024, 1.028, 0.03, steel),
    (-0.024, 1.028, 0.03, steel),
]:
    cyl(D * z, D, r, h, m, 0.003, 256)
for z in [-0.049, 0.049, 0.071, -0.071]:
    tor(D * z, D, math.sqrt(1 - z * z), 0.003, steel if abs(z) < 0.06 else titan)
for i in range(48):
    a = i * pi / 24
    v = U * cos(a) + W * sin(a)
    p = 0.978 * v
    cyl(p + D * 0.05, D, 0.027, 0.02, titan)
    cyl(p + D * 0.066, D, 0.019, 0.018, steel, 0.001, 6)
    cyl(p + D * 0.076, D, 0.009, 0.005, black, 0.0004, 6)
    cyl(v * 1.026 + D * 0.024, v, 0.009, 0.007, titan, 0.001, 12)
for i in range(4):
    a = i * pi / 2 + 1.285
    v = U * cos(a) + W * sin(a)
    n = (D * 0.58 + v * 0.815).normalized()
    k = (D + v * 0.48).normalized()
    p = n * 0.99
    cyl(p, n, 0.108, 0.05, titan)
    cyl(p + n * 0.034, n, 0.094, 0.035, steel)
    tor(p + n * 0.049, n, 0.079, 0.008, black)
    p += n * 0.047
    for z, r, h, m, end in [
        (0.047, 0.075, 0.135, steel, 0.062),
        (0.12, 0.063, 0.029, titan, 0.063),
        (0.18, 0.05, 0.106, white, 0.049),
        (0.225, 0.053, 0.022, black, 0.053),
        (0.26, 0.05, 0.05, steel, 0.044),
        (0.304, 0.044, 0.036, blue, 0.044),
        (0.35, 0.044, 0.058, steel, 0.03),
        (0.41, 0.028, 0.075, titan, 0.027),
    ]:
        cyl(p + k * z, k, r, h, m, 0.002, 48, end)
    for j in range(4):
        tor(p + k * (0.14 + j * 0.019), k, 0.049, 0.003, white)
    length = [2.95, 1.77, 2.27, 1.68][i]
    cyl(p + k * (length / 2 + 0.435), k, 0.019, length, steel, 0.0008, 32, 0.008)
    for t in [0.14, 0.58, 0.98]:
        cyl(p + k * (0.435 + length * t), k, 0.022 - 0.011 * t, 0.044, titan)
for i in range(2):
    n = (D * 0.75 - W * 0.53 + U * (0.32 - i * 0.64)).normalized()
    cyl(n, n, 0.053, 0.029, steel)
    cyl(n * 1.018, n, 0.041, 0.016, black)
    tor(n * 1.026, n, 0.031, 0.004, titan)
for i in range(12):
    a = i * pi / 6
    v = U * cos(a) + W * sin(a)
    n = (D * 0.83 + v * 0.558).normalized()
    cyl(n, n, 0.013, 0.005, titan, 0.001, 12)
# A dark environment with broad, cool reflections in the curved metal.
world = b.data.worlds.new("Orbital light")
sc.world = world
world.use_nodes = True
nodes = world.node_tree.nodes
links = world.node_tree.links
direction = nodes.new("ShaderNodeTexCoord").outputs["Normal"]


def reflection(source, falloff, color):
    alignment = nodes.new("ShaderNodeVectorMath")
    alignment.operation = "DOT_PRODUCT"
    links.new(direction, alignment.inputs[0])
    alignment.inputs[1].default_value = V(source).normalized()
    weight = nodes.new("ShaderNodeMath")
    weight.operation = "POWER"
    weight.inputs[1].default_value = falloff
    weight.use_clamp = True
    positive = nodes.new("ShaderNodeMath")
    positive.operation = "MAXIMUM"
    links.new(alignment.outputs["Value"], positive.inputs[0])
    links.new(positive.outputs[0], weight.inputs[0])

    tint = nodes.new("ShaderNodeVectorMath")
    tint.operation = "SCALE"
    tint.inputs[0].default_value = color
    links.new(weight.outputs[0], tint.inputs["Scale"])
    return tint.outputs["Vector"]


base = nodes.new("ShaderNodeRGB")
base.outputs[0].default_value = (0.028, 0.037, 0.063, 1)
ambient = base.outputs[0]
for source, falloff, color in [
    ((0.75, 0.35, -0.5), 4, (0.08, 0.17, 0.40)),
    ((-0.65, 0.7, 0.25), 4, (0.56, 0.58, 0.62)),
    ((-0.15, -0.86, 0.5), 3, (0.095, 0.13, 0.22)),
]:
    combined = nodes.new("ShaderNodeVectorMath")
    combined.operation = "ADD"
    links.new(ambient, combined.inputs[0])
    links.new(reflection(source, falloff, color), combined.inputs[1])
    ambient = combined.outputs["Vector"]
links.new(ambient, nodes["Background"].inputs["Color"])


def area_light(name, location, width, height, power, color):
    b.ops.object.light_add(type="AREA", location=location)
    light = b.context.object
    light.name = name
    light.rotation_euler = (-V(location)).to_track_quat("-Z", "Y").to_euler()
    light.data.shape = "ELLIPSE"
    light.data.size = width
    light.data.size_y = height
    light.data.energy = power
    light.data.color = color


# A white source grazes the upper hull. Blue light wraps the opposite rim.
area_light("Daylight", (-4, 5, 1.8), 3.4, 5.2, 620, (0.91, 0.96, 1.0))
area_light("Blue rim", (4, 1, -3.4), 1.7, 5.8, 350, (0.13, 0.35, 1.0))
area_light("Antenna fill", (-3.5, -2.7, -1.5), 6, 3, 215, (0.53, 0.68, 1.0))
area_light("Front bounce", (1.2, -3.8, 3.8), 7, 6, 92, (0.61, 0.74, 1.0))
b.ops.object.camera_add(location=(-1.5, -1.5, 12))
cam = b.context.object
cam.data.type = "ORTHO"
cam.data.ortho_scale = 5.4
sc.camera = cam
b.ops.render.render(write_still=True)
