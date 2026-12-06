# Speech models (downloaded on request, not bundled)

NøteCraft does not ship any speech model. The person downloads them from Settings, Meetings, and can delete them there.

- **Whisper** (OpenAI), MIT License. The ggml conversions of whisper.cpp are by Georgi Gerganov, MIT License. Source: https://huggingface.co/ggerganov/whisper.cpp
- **Parakeet TDT 0.6B v3** (NVIDIA), Creative Commons Attribution 4.0 (CC BY 4.0). ONNX conversion and int8 quantization by istupakov. Source: https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx
  Original model: https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3. Changes: converted to ONNX and quantized to int8.
- **WeSpeaker ResNet34 (VoxCeleb)**, Creative Commons Attribution 4.0 (CC BY 4.0), used to tell speakers apart. Source: https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM (ONNX file, downloaded unchanged at a fixed revision).
- **Embedding models for the search by meaning** (Qwen3 Embedding 0.6B, Apache 2.0; BGE-M3, MIT License) are run by the person's own Ollama and downloaded by it, not by NøteCraft.
- **ONNX Runtime** (Microsoft), MIT License, linked into the application to run Parakeet, through the `ort` and `parakeet-rs` crates.
