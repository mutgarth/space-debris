import Foundation
import CoreML

let cwd = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
if CommandLine.arguments.contains("--compile") {
    let result = try MLModel.compileModel(at: cwd.appendingPathComponent("Juri.mlpackage"))
    try FileManager.default.moveItem(at: result, to: cwd.appendingPathComponent("Juri.mlmodelc"))
    exit(0)
}
let rows = try JSONDecoder().decode([[[Double]]].self, from: Data(contentsOf: cwd.appendingPathComponent("tensors.json")))
let config = MLModelConfiguration()
config.computeUnits = .cpuOnly
let started = ProcessInfo.processInfo.systemUptime
let model = try MLModel(contentsOf:cwd.appendingPathComponent("Juri.mlmodelc"),configuration:config)
print("load", (ProcessInfo.processInfo.systemUptime-started)*1000)
for (i,row) in rows.enumerated() {
    try autoreleasepool {
        var values: [String:MLMultiArray] = [:]
        for (k, name) in ["ids","mask","pool"].enumerated() {
            let dims: [[NSNumber]] = [[1,224],[224],[6,224]]
            let tensor = try MLMultiArray(shape:dims[k],dataType:k == 0 ? .int32 : .float32)
            precondition(tensor.count == row[k].count)
            for j in 0..<tensor.count { tensor[j] = NSNumber(value:row[k][j]) }
            values[name] = tensor
        }
        let example = try MLDictionaryFeatureProvider(dictionary:values)
        let t = ProcessInfo.processInfo.systemUptime
        let result = try model.prediction(from:example)
        let logits = result.featureValue(for:"logits")!.multiArrayValue!
        let prob = 1.0 / (1.0 + exp(logits[1-i%2].doubleValue - logits[i%2].doubleValue))
        print(i,prob,(ProcessInfo.processInfo.systemUptime-t)*1000)
    }
}
