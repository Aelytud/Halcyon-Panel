{{- define "alekto.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "alekto.fullname" -}}
{{- if .Values.fullnameOverride -}}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- $name := default .Chart.Name .Values.nameOverride -}}
{{- if contains $name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name $name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{- define "alekto.chart" -}}
{{- printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "alekto.labels" -}}
helm.sh/chart: {{ include "alekto.chart" . }}
app.kubernetes.io/part-of: alekto
app.kubernetes.io/managed-by: {{ .Release.Service }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
{{- end -}}

{{- define "alekto.componentLabels" -}}
{{ include "alekto.labels" .root }}
app.kubernetes.io/name: {{ include "alekto.name" .root }}
app.kubernetes.io/instance: {{ .root.Release.Name }}
app.kubernetes.io/component: {{ .component }}
{{- end -}}

{{- define "alekto.selectorLabels" -}}
app.kubernetes.io/name: {{ include "alekto.name" .root }}
app.kubernetes.io/instance: {{ .root.Release.Name }}
app.kubernetes.io/component: {{ .component }}
{{- end -}}

{{- define "alekto.backendImage" -}}
{{- $tag := default .Chart.AppVersion .Values.images.backend.tag -}}
{{- printf "%s:%s" .Values.images.backend.repository $tag -}}
{{- end -}}

{{- define "alekto.webImage" -}}
{{- $tag := default .Chart.AppVersion .Values.images.web.tag -}}
{{- printf "%s:%s" .Values.images.web.repository $tag -}}
{{- end -}}

{{- define "alekto.secretName" -}}
{{- if .Values.auth.existingSecret -}}
{{- .Values.auth.existingSecret -}}
{{- else -}}
{{- printf "%s-auth-secret" (include "alekto.fullname" .) -}}
{{- end -}}
{{- end -}}
