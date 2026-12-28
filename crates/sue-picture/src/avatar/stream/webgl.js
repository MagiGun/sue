// Use premultiplied pixels for both texture filtering and composition.
// A soft, animated matte needs the base's sampled alpha, not a binary stencil.
function webGL(canvas) {
    const options = { alpha: true, premultipliedAlpha: true, antialias: true, depth: false, stencil: false };
    const modern = canvas.getContext('webgl2', options);
    const gl = modern || canvas.getContext('webgl', options);
    if (!gl) return null;
    try {
        return makeGL(gl, !!modern);
    } catch (_) {
        gl.getExtension('WEBGL_lose_context')?.loseContext();
        return null;
    }
}

function makeGL(gl, modern) {
    const max = gl.getParameter(gl.MAX_TEXTURE_SIZE);
    if (puppet.parts.some(p => p.image.naturalWidth > max || p.image.naturalHeight > max)) {
        throw new Error('Texture size');
    }
    const precision = gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT)?.precision ? 'highp' : 'mediump';
    const prefix = modern ? '#version 300 es\n' : '';
    const lookup = modern ? 'texture' : 'texture2D';
    const program = gl.createProgram();
    function shader(type, code) {
        const shader = gl.createShader(type);
        gl.shaderSource(shader, prefix + code);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error('Shader');
        gl.attachShader(program, shader);
        gl.deleteShader(shader);
    }
    shader(gl.VERTEX_SHADER, `
        ${modern ? 'in' : 'attribute'} vec2 position, uv;
        ${modern ? 'out' : 'varying'} ${precision} vec2 coord;
        uniform vec4 projection;
        void main() {
            gl_Position = vec4(position * projection.xy + projection.zw, 0.0, 1.0);
            coord = uv;
        }`);
    shader(gl.FRAGMENT_SHADER, `
        precision ${precision} float;
        ${modern ? 'in' : 'varying'} vec2 coord;
        ${modern ? 'out vec4 pixel;' : ''}
        uniform sampler2D art, matte;
        uniform vec2 inverseSize;
        uniform float opacity;
        uniform bool clipped;
        void main() {
            vec4 color = ${lookup}(art, coord) * opacity;
            if (clipped) color *= ${lookup}(matte, gl_FragCoord.xy * inverseSize).a;
            ${modern ? 'pixel' : 'gl_FragColor'} = color;
        }`);
    gl.bindAttribLocation(program, 0, 'position');
    gl.bindAttribLocation(program, 1, 'uv');
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error('Program');
    gl.useProgram(program);
    gl.enableVertexAttribArray(0);
    gl.enableVertexAttribArray(1);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0, 0, 0, 0);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    const uniform = key => gl.getUniformLocation(program, key);
    const projection = uniform('projection'), inverseSize = uniform('inverseSize');
    const opacity = uniform('opacity'), clipped = uniform('clipped');
    gl.uniform1i(uniform('art'), 0);
    gl.uniform1i(uniform('matte'), 1);

    const TEX = gl.TEXTURE_2D;
    function texture(min, mag) {
        const id = gl.createTexture();
        gl.bindTexture(TEX, id);
        gl.texParameteri(TEX, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(TEX, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.texParameteri(TEX, gl.TEXTURE_MIN_FILTER, min);
        gl.texParameteri(TEX, gl.TEXTURE_MAG_FILTER, mag);
        return id;
    }
    function buffer(target, data, use) {
        const id = gl.createBuffer();
        gl.bindBuffer(target, id);
        gl.bufferData(target, data, use);
        return id;
    }
    const power2 = n => !(n & (n - 1));
    const gpu = puppet.parts.map(part => {
        const img = part.image;
        const mip = modern || (power2(img.naturalWidth) && power2(img.naturalHeight));
        const image = texture(mip ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR, gl.LINEAR);
        gl.texImage2D(TEX, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
        if (mip) gl.generateMipmap(TEX);
        return {
            image, revision: part.revision,
            xy: buffer(gl.ARRAY_BUFFER, part.xy, part.bindings.length ? gl.DYNAMIC_DRAW : gl.STATIC_DRAW),
            uv: buffer(gl.ARRAY_BUFFER, part.uvs, gl.STATIC_DRAW),
            index: buffer(gl.ELEMENT_ARRAY_BUFFER, part.triangles, gl.STATIC_DRAW)
        };
    });
    if (gl.getError() !== gl.NO_ERROR) throw new Error('Texture upload');

    const masked = puppet.parts.some(part => part.clip_to !== null);
    const fbo = masked ? gl.createFramebuffer() : null;
    const matte = masked ? texture(gl.NEAREST, gl.NEAREST) : null;
    let width = 0, height = 0;
    function maskTexture(id) {
        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(TEX, id);
        gl.activeTexture(gl.TEXTURE0);
    }
    maskTexture(gpu[0].image);

    function draw(index, useMask) {
        const part = puppet.parts[index], data = gpu[index];
        gl.bindBuffer(gl.ARRAY_BUFFER, data.xy);
        if (data.revision !== part.revision) {
            gl.bufferSubData(gl.ARRAY_BUFFER, 0, part.xy);
            data.revision = part.revision;
        }
        gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        gl.bindBuffer(gl.ARRAY_BUFFER, data.uv);
        gl.vertexAttribPointer(1, 2, gl.FLOAT, false, 0, 0);
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, data.index);
        gl.bindTexture(TEX, data.image);
        gl.uniform1f(opacity, part.alpha);
        gl.uniform1i(clipped, useMask ? 1 : 0);
        gl.drawElements(gl.TRIANGLES, part.triangles.length, gl.UNSIGNED_SHORT, 0);
    }

    function render(frame) {
        if (width !== frame.width || height !== frame.height) {
            width = frame.width;
            height = frame.height;
            if (gl.drawingBufferWidth !== width || gl.drawingBufferHeight !== height) throw new Error('Viewport');
            gl.viewport(0, 0, width, height);
            gl.uniform2f(inverseSize, 1 / width, 1 / height);
            if (masked) {
                gl.bindTexture(TEX, matte);
                gl.texImage2D(TEX, 0, gl.RGBA, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
                gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
                gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, TEX, matte, 0);
                if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE ||
                    gl.getError() !== gl.NO_ERROR) throw new Error('Matte');
                gl.bindFramebuffer(gl.FRAMEBUFFER, null);
            }
        }
        gl.uniform4f(projection, 2 * frame.scale / width, -2 * frame.scale / height,
            2 * frame.x / width - 1, 1 - 2 * frame.y / height);
        gl.clear(gl.COLOR_BUFFER_BIT);
        let base = -1;
        for (let i = 0; i < puppet.parts.length; i++) {
            const part = puppet.parts[i], clip = part.clip_to;
            if (!part.alpha || (clip !== null && !puppet.parts[clip].alpha)) continue;
            if (clip !== null && clip !== base) {
                // Keep the attached texture off all samplers while writing.
                maskTexture(gpu[clip].image);
                gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
                gl.clear(gl.COLOR_BUFFER_BIT);
                draw(clip, false);
                gl.bindFramebuffer(gl.FRAMEBUFFER, null);
                maskTexture(matte);
                base = clip;
            }
            draw(i, clip !== null);
        }
    }
    return {
        render, name: modern ? 'WebGL 2' : 'WebGL',
        dispose() { gl.getExtension('WEBGL_lose_context')?.loseContext(); }
    };
}
