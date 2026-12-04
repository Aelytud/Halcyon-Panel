{{- define "halcyon.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "halcyon.fullname" -}}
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

{{- define "halcyon.chart" -}}
{{- printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "halcyon.labels" -}}
helm.sh/chart: {{ include "halcyon.chart" . }}
app.kubernetes.io/part-of: halcyon
app.kubernetes.io/managed-by: {{ .Release.Service }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
{{- end -}}

{{- define "halcyon.componentLabels" -}}
{{ include "halcyon.labels" .root }}
app.kubernetes.io/name: {{ include "halcyon.name" .root }}
app.kubernetes.io/instance: {{ .root.Release.Name }}
app.kubernetes.io/component: {{ .component }}
{{- end -}}

{{- define "halcyon.selectorLabels" -}}
app.kubernetes.io/name: {{ include "halcyon.name" .root }}
app.kubernetes.io/instance: {{ .root.Release.Name }}
app.kubernetes.io/component: {{ .component }}
{{- end -}}

{{- define "halcyon.backendImage" -}}
{{- $tag := default .Chart.AppVersion .Values.images.backend.tag -}}
{{- printf "%s:%s" .Values.images.backend.repository $tag -}}
{{- end -}}

{{- define "halcyon.webImage" -}}
{{- $tag := default .Chart.AppVersion .Values.images.web.tag -}}
{{- printf "%s:%s" .Values.images.web.repository $tag -}}
{{- end -}}

{{- define "halcyon.secretName" -}}
{{- if .Values.auth.existingSecret -}}
{{- .Values.auth.existingSecret -}}
{{- else -}}
{{- printf "%s-auth-secret" (include "halcyon.fullname" .) -}}
{{- end -}}
{{- end -}}
