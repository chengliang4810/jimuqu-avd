$ErrorActionPreference = "Stop"
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    docker buildx build --platform linux/amd64 --target fnos --output type=local,dest=dist/fpk .
    if ($LASTEXITCODE) { throw "飞牛原生包构建失败" }
} finally {
    Pop-Location
}
