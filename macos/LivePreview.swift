import AppKit
import Metal

// Display-only estimates relative to the last completed finish. Never feed
// draft pixels back into this filter, the project, or the export path.
final class DraftRenderer {
    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private let pipeline: MTLComputePipelineState
    private var source: CGImage?
    private var input: MTLTexture?
    private var output: MTLTexture?
    private let space = CGColorSpace(name:CGColorSpace.sRGB)!

    init?() {
        guard let gpu = MTLCreateSystemDefaultDevice(),
              let queue = gpu.makeCommandQueue(),
              let module = try? gpu.makeLibrary(source:Self.shader, options:nil),
              let function = module.makeFunction(name:"draft"),
              let pipeline = try? gpu.makeComputePipelineState(function:function) else { return nil }
        device = gpu
        self.queue = queue
        self.pipeline = pipeline
    }

    // Bound texture size even for drizzle and mosaics. Upload once per source.
    private func prepare(_ image: CGImage) -> Bool {
        if image === source { return true }
        let scale = min(1, 2048 / Double(max(image.width, image.height)))
        let w = max(1, Int((Double(image.width)*scale).rounded()))
        let h = max(1, Int((Double(image.height)*scale).rounded()))
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat:.rgba8Unorm, width:w, height:h, mipmapped:false)
        descriptor.storageMode = .shared
        descriptor.usage = [.shaderRead, .shaderWrite]
        guard let src = device.makeTexture(descriptor:descriptor),
              let dst = device.makeTexture(descriptor:descriptor),
              let ctx = CGContext(data:nil, width:w, height:h, bitsPerComponent:8, bytesPerRow:w*4,
                                  space:space, bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue),
              let bytes = ctx.data else { return false }
        ctx.interpolationQuality = .high
        ctx.draw(image, in:CGRect(x:0,y:0,width:w,height:h))
        src.replace(region:MTLRegionMake2D(0,0,w,h), mipmapLevel:0, withBytes:bytes, bytesPerRow:w*4)
        input = src
        output = dst
        source = image
        return true
    }

    static func supports(_ baseline: Settings, _ values: Settings) -> Bool {
        guard !hasSelectiveEdits(baseline), !hasSelectiveEdits(values) else { return false }
        let supported: Set<String> = ["mid", "black", "sat", "green", "chroma"]
        return baseline.keys == values.keys && values.allSatisfy {
            supported.contains($0.key) || baseline[$0.key] == $0.value
        }
    }

    func draw(_ image: CGImage, from baseline: Settings, to values: Settings) -> CGImage? {
        guard Self.supports(baseline, values), prepare(image), let input, let output,
              let command = queue.makeCommandBuffer(), let encoder = command.makeComputeCommandEncoder() else { return nil }
        let w = input.width, h = input.height
        func delta(_ key: String) -> Float {
            Float((values[key] ?? 0) - (baseline[key] ?? 0))
        }
        func odds(_ s: Settings) -> Double {
            let mid = s["mid"] ?? 0.5
            return (1 - mid) / max(mid,0.001)
        }
        var light = SIMD2<Float>(Float(odds(values)/max(odds(baseline),0.001)), delta("black"))
        var colour = SIMD4<Float>(delta("sat") / max(1, Float(baseline["sat"] ?? 1)),
                                  delta("green"), delta("chroma"), 0)
        encoder.setComputePipelineState(pipeline)
        encoder.setTexture(input,index:0)
        encoder.setTexture(output,index:1)
        encoder.setBytes(&light,length:8,index:0)
        encoder.setBytes(&colour,length:16,index:1)
        encoder.dispatchThreadgroups(MTLSize(width:(w+15)/16,height:(h+15)/16,depth:1),
                                     threadsPerThreadgroup:MTLSize(width:16,height:16,depth:1))
        encoder.endEncoding()
        command.commit()
        command.waitUntilCompleted()
        guard command.status == .completed else { return nil }
        var pixels = Data(count:w*h*4)
        pixels.withUnsafeMutableBytes { buffer in
            output.getBytes(buffer.baseAddress!,bytesPerRow:w*4,from:MTLRegionMake2D(0,0,w,h),mipmapLevel:0)
        }
        guard let provider = CGDataProvider(data:pixels as CFData) else { return nil }
        return CGImage(width:w,height:h,bitsPerComponent:8,bitsPerPixel:32,bytesPerRow:w*4,
                       space:space,bitmapInfo:CGBitmapInfo(rawValue:CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider:provider,decode:nil,shouldInterpolate:true,intent:.defaultIntent)
    }

    private static let shader = """
    #include <metal_stdlib>
    using namespace metal;
    float luma(float3 c) { return dot(c, float3(.2126,.7152,.0722)); }
    kernel void draft(texture2d<float, access::read> src [[texture(0)]],
                      texture2d<float, access::write> dst [[texture(1)]],
                      constant float2 &light [[buffer(0)]], constant float4 &colour [[buffer(1)]],
                      uint2 p [[thread_position_in_grid]]) {
        int2 size = int2(src.get_width(),src.get_height());
        if (any(int2(p) >= size)) return;
        float3 c = src.read(p).rgb;
        float y = luma(c);
        if (colour.z != 0) {
            float3 sum = 0;
            float weight = 0;
            for (int j=-2;j<=2;j++) for (int i=-2;i<=2;i++) {
                float3 q = src.read(uint2(clamp(int2(p)+int2(i,j),int2(0),size-1))).rgb;
                float dy = luma(q)-y;
                float range = 1 + 144*dy*dy + 20*dot(q-c,q-c);
                float k = 1 / ((1 + .25*(i*i+j*j))*range*range);
                sum += k*q;
                weight += k;
            }
            float3 correction = sum/weight-c;
            c += colour.z*(correction-luma(correction));
        }
        c = saturate((c-light.y)/max(1-light.y,.01f));
        c = c*light.x / (1 + c*(light.x-1));
        c += colour.x*(c-dot(c,float3(1.f/3)));
        c.g -= colour.y*max(0.f,c.g-.5*(c.r+c.b));
        dst.write(float4(saturate(c),1),p);
    }
    """
}

// The main thread owns scheduling. Keep one GPU job and one replaceable
// request so that dragging quickly never creates a backlog of frames.
final class LivePreview {
    private let queue = DispatchQueue(label:"Darkroom.Metal", qos:.userInteractive)
    private lazy var renderer = DraftRenderer()
    let available = MTLCreateSystemDefaultDevice() != nil
    private var generation = 0
    private var running = false
    private var next: (() -> Void)?
    private var source: NSImage?
    private var pixels: CGImage?

    func invalidate() {
        generation &+= 1
        next = nil
        source = nil
        pixels = nil
    }

    func submit(_ image: NSImage, from baseline: Settings, to values: Settings, show: @escaping (NSImage) -> Void) {
        if source !== image {
            invalidate()
            source = image
            pixels = image.cgImage(forProposedRect:nil,context:nil,hints:nil)
        }
        guard let pixels else { return }
        let ticket = generation, size = image.size
        let launch = { [weak self] in
            guard let self else { return }
            self.running = true
            self.queue.async {
                let frame = self.renderer?.draw(pixels,from:baseline,to:values)
                DispatchQueue.main.async {
                    if self.generation == ticket, let frame {
                        show(NSImage(cgImage:frame,size:size))
                    }
                    self.running = false
                    let queued = self.next
                    self.next = nil
                    queued?()
                }
            }
        }
        if running { next = launch } else { launch() }
    }
}
