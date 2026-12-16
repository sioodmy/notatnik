import bpy as b, math, sys
from mathutils import Vector as V
from math import sin, cos, pi

b.ops.wm.read_factory_settings(use_empty=True)
sc = b.context.scene
sc.render.engine = "CYCLES"
sc.cycles.samples = 6 if "test" in sys.argv else 36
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


al = mat("aluminium", (0.78, 0.78, 0.77), 0.195, 1, True)
steel = mat("polished", (0.7, 0.69, 0.66), 0.145)
titan = mat("bolts", (0.27, 0.26, 0.25), 0.26)
black = mat("gasket", (0.014, 0.014, 0.014), 0.31, 0.45)
red = mat("vermilion", (0.012, 0.105, 0.84), 0.32, 0.42)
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
        (0.304, 0.044, 0.036, red, 0.044),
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
# curved studio reflection
world = b.data.worlds.new("studio")
sc.world = world
world.use_nodes = True
nodes = world.node_tree.nodes
link = world.node_tree.links
tex = nodes.new("ShaderNodeTexCoord")
dot = nodes.new("ShaderNodeVectorMath")
dot.operation = "DOT_PRODUCT"
dot.inputs[1].default_value = (-0.105, -0.98, 0.13)
link.new(tex.outputs["Normal"], dot.inputs[0])
add = nodes.new("ShaderNodeMath")
add.operation = "MULTIPLY_ADD"
add.inputs[1].default_value = 0.5
add.inputs[2].default_value = 0.5
link.new(dot.outputs["Value"], add.inputs[0])
ramp = nodes.new("ShaderNodeValToRGB")
link.new(add.outputs[0], ramp.inputs[0])
c = ramp.color_ramp
c.elements.remove(c.elements[1])
for j, (x, t) in enumerate(
    [
        (0, 0.08),
        (0.19, 0.012),
        (0.38, 0.024),
        (0.46, 0.005),
        (0.485, 0.021),
        (0.51, 0.8),
        (0.55, 1.55),
        (0.78, 0.43),
        (1, 0.19),
    ]
):
    e = c.elements.new(x) if j else c.elements[0]
    e.color = (t, t * 0.985, t * 0.955, 1)
link.new(ramp.outputs[0], nodes["Background"].inputs[0])


def light(v, w, h, p, color=(1, 1, 1)):
    b.ops.object.light_add(type="AREA", location=v)
    o = b.context.object
    o.rotation_euler = (-V(v)).to_track_quat("-Z", "Y").to_euler()
    l = o.data
    l.shape = "RECTANGLE"
    l.size = w
    l.size_y = h
    l.energy = p
    l.color = color


light((-4, 5, 1.5), 4, 5, 1150)
light((1, 5, -4), 6, 1, 1150)
light((5, -0.4, -3), 1, 6, 440)
light((-4, -3, -4), 5, 1, 490)
light((2, -4, -1), 4, 2, 85, (0.035, 0.22, 1))
light((-3, 0.3, 4), 0.35, 5, 65)
b.ops.object.camera_add(location=(-1.5, -1.5, 12))
cam = b.context.object
cam.data.type = "ORTHO"
cam.data.ortho_scale = 5.4
sc.camera = cam
b.ops.render.render(write_still=True)
